//! `catalog-status [--json]`: what the declared `catalogs:` tree's last load dropped, by reason
//! and by element - `github.com/telekom/sutura#2138` part d. Split out of `commands.rs` to keep
//! that file under the hygiene gate's line cap.

use std::fmt::Write as _;
use std::process::ExitCode;

/// `catalog-status [--json]`: what the declared `catalogs:` tree's last load dropped, by reason and
/// by element - `github.com/telekom/sutura#2138` part d.
///
/// Reads `catalogs:` through the SAME opener `sutura serve` and `sutura mcp` both call -
/// `crate::catalog::open_catalog`/`load` - rather than a directory argument, so a shared-service-
/// user deployment checks the catalog it actually serves. The status printed is read back from
/// each opened catalog's own [`sutura_domain::pinned::SemanticCatalog::load_status`] after that one
/// load, never a second accounting pass.
///
/// **Prints the offender list by default** - URN, platform, element path and reason - unlike the
/// counts-only default over HTTP/MCP: the two-scope split that gates the list behind
/// `sutura:catalog.status.detail` there exists to keep it from a caller narrower than the operator,
/// and there is no narrower caller at this terminal to keep it from. `--json` renders the identical
/// data as one object for a caller that parses the output instead of reading it.
///
/// **Exits non-zero whenever anything was dropped**, clean run or not: a load that silently kept
/// going and said so is still not success for a command whose only job is to report it, so this
/// does not go through [`crate::commands::report`] - that helper's `Ok(())` is always
/// [`ExitCode::SUCCESS`], which is the wrong shape here.
pub(crate) fn catalog_status(args: &[String]) -> ExitCode {
    let json = matches!(args.first().map(String::as_str), Some("--json"));
    match catalog_status_load() {
        Ok((status, per_catalog)) => {
            println!("{}", render_catalog_status_with_per_catalog(&status, &per_catalog, json));
            if status.total() > 0 {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(message) => {
            eprintln!("sutura: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The I/O half of [`catalog_status`]: opens and loads the declared catalog tree and reads back its
/// status. Split out so [`render_catalog_status_with_per_catalog`] - the formatting half - is unit-testable against a
/// status built by hand, with no settings or catalog to open.
type CatalogStatusLoad = Result<
    (
        sutura_domain::pinned::CatalogLoadStatus,
        Vec<sutura_domain::pinned::PerCatalogStatus>,
    ),
    String,
>;

fn catalog_status_load() -> CatalogStatusLoad {
    let settings = crate::sources::configured()?;
    let outbound = crate::serve::outbound::resolve(&settings)?;
    let catalogs = crate::catalog::open_catalog(settings.catalogs(), outbound.as_ref())?;
    let (pinned, per_catalog) = crate::catalog::load_with_per_catalog_status(&catalogs)?;
    // `github.com/telekom/sutura#2142`: the kept-model count is a property of the composed bundle
    // this load produced, not of any one catalog's own drop bookkeeping - attached once, here,
    // rather than re-derived per adapter.
    let models = pinned.definitions().models().len();
    let merged = crate::catalog::load_status(&catalogs).with_model_count(models);
    Ok((merged, per_catalog))
}

/// `catalog-status`'s stdout, in either shape - the human-readable listing, or the same data as one
/// JSON object when `json` is set. Never includes a trailing newline; the caller's `println!` adds
/// exactly one.
///
/// `github.com/telekom/sutura#2147`: pulled out of `render_catalog_status` under a new name - a
/// `Mixed` deployment's per-catalog breakdown - rather than widening that function's own signature,
/// so every pre-existing caller and test of `render_catalog_status` stays byte-identical to main.
/// Groups `status`'s already-bounded [`CatalogLoadStatus::offenders`] by reason, in `BTreeMap`
/// (so stable, sorted-by-code) order - `github.com/telekom/sutura#2152` part b. The offender list
/// itself arrives interleaved across reasons in encounter order; rendering it grouped is what
/// makes every retained reason visible to a reader scanning the output, rather than a reason that
/// happened to be encountered late scrolling past unnoticed among a common one's many lines.
type GroupedByReason<'a> = Vec<(&'static str, Vec<&'a sutura_domain::pinned::SkippedElement>)>;

fn grouped_by_reason(status: &sutura_domain::pinned::CatalogLoadStatus) -> GroupedByReason<'_> {
    let mut grouped: std::collections::BTreeMap<&'static str, Vec<&sutura_domain::pinned::SkippedElement>> =
        std::collections::BTreeMap::new();
    for offender in status.offenders() {
        grouped.entry(offender.reason()).or_default().push(offender);
    }
    grouped.into_iter().collect()
}

fn render_catalog_status_with_per_catalog(
    status: &sutura_domain::pinned::CatalogLoadStatus,
    per_catalog: &[sutura_domain::pinned::PerCatalogStatus],
    json: bool,
) -> String {
    if json {
        let offenders: Vec<serde_json::Value> = grouped_by_reason(status)
            .into_iter()
            .flat_map(|(_, shown)| shown)
            .map(|offender| {
                serde_json::json!({
                    "urn": offender.urn(),
                    "platform": offender.platform(),
                    "element": offender.element(),
                    "reason": offender.reason(),
                })
            })
            .collect();
        let truncated = status.total() > offenders.len();
        let per_catalog: Vec<serde_json::Value> = per_catalog
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "name": entry.name(),
                    "total": entry.status().total(),
                    "models": entry.status().models(),
                    "degraded": entry.degraded(),
                })
            })
            .collect();
        let value = serde_json::json!({
            "total": status.total(),
            "counts": status.counts(),
            "offenders": offenders,
            "truncated": truncated,
            "models": status.models(),
            "per_catalog": per_catalog,
        });
        return serde_json::to_string_pretty(&value).unwrap_or_default();
    }
    let mut out = if status.is_empty() {
        format!("clean - this load dropped nothing ({} model(s) kept)", status.models())
    } else {
        let mut out = format!("dropped {} element(s), {} model(s) kept", status.total(), status.models());
        for (reason, count) in status.counts() {
            write!(out, "\n  {reason:<20}{count}").unwrap_or_default();
        }
        let by_reason = grouped_by_reason(status);
        let shown_total: usize = by_reason.iter().map(|(_, shown)| shown.len()).sum();
        if shown_total > 0 {
            write!(
                out,
                "\n\noffenders ({shown_total} of {} shown, grouped by reason):",
                status.total()
            )
            .unwrap_or_default();
            for (reason, shown) in by_reason {
                let reason_count = status.counts().get(reason).copied().unwrap_or(shown.len());
                write!(out, "\n  {reason} ({} of {reason_count}):", shown.len()).unwrap_or_default();
                for offender in shown {
                    write!(
                        out,
                        "\n    urn={} platform={} element={} reason={}",
                        offender.urn(),
                        offender.platform().unwrap_or("-"),
                        offender.element().unwrap_or("-"),
                        offender.reason(),
                    )
                    .unwrap_or_default();
                }
            }
        }
        out
    };
    if !per_catalog.is_empty() {
        write!(out, "\n\nper catalog:").unwrap_or_default();
        for entry in per_catalog {
            write!(
                out,
                "\n  {}: {} model(s) kept{}",
                entry.name(),
                entry.status().models(),
                if entry.degraded() { " (degraded - 0 models kept)" } else { "" },
            )
            .unwrap_or_default();
        }
    }
    out
}

/// `catalog-status`'s stdout for a status with no `Mixed` deployment to say anything about -
/// main's own name and signature, kept exactly so every pre-existing test here stays
/// byte-identical to main; see [`render_catalog_status_with_per_catalog`] for the `Mixed` case.
#[cfg(test)]
fn render_catalog_status(status: &sutura_domain::pinned::CatalogLoadStatus, json: bool) -> String {
    render_catalog_status_with_per_catalog(status, &[], json)
}

/// `catalog-status`'s formatting half, built by hand against [`CatalogLoadStatus`] directly -
/// `github.com/telekom/sutura#2138` part d - so it needs no catalog to open and no fixture to
/// load, unlike the acceptance test in `tests/catalog_status.rs`.
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sutura_domain::pinned::{CatalogLoadStatus, PerCatalogStatus, SkippedElement};

    use super::{render_catalog_status, render_catalog_status_with_per_catalog};

    #[test]
    fn a_clean_status_renders_the_same_sentence_in_either_mode() {
        let clean = CatalogLoadStatus::default();
        assert_eq!(
            render_catalog_status(&clean, false),
            "clean - this load dropped nothing (0 model(s) kept)"
        );
        let json = render_catalog_status(&clean, true);
        let value: serde_json::Value = serde_json::from_str(&json).expect("clean --json is valid JSON");
        assert_eq!(value["total"], 0);
        assert_eq!(value["offenders"], serde_json::json!([]));
        assert_eq!(value["truncated"], false);
    }

    /// `github.com/telekom/sutura#2142`: a zero-model load is a nonzero `total` alongside a
    /// `models: 0` JSON field, and a degraded `Mixed` catalog entry shows the same thing in the
    /// per-catalog section - visible here, not only inferable from `GET /catalog` coming back
    /// empty.
    #[test]
    fn a_zero_model_load_shows_zero_models_alongside_the_skip_counts() {
        let mut counts = BTreeMap::new();
        counts.insert("empty_capabilities", 1);
        let status = CatalogLoadStatus::with_offenders(1, counts, Vec::new()).with_model_count(0);
        let json = render_catalog_status_with_per_catalog(&status, &[], true);
        let value: serde_json::Value = serde_json::from_str(&json).expect("--json is valid JSON");
        assert_eq!(value["models"], 0);
        assert_eq!(value["total"], 1);

        let per_catalog = vec![PerCatalogStatus::new(String::from("broken"), status)];
        let rendered = render_catalog_status_with_per_catalog(&CatalogLoadStatus::default(), &per_catalog, false);
        assert!(rendered.contains("per catalog:"), "{rendered}");
        assert!(rendered.contains("broken: 0 model(s) kept (degraded"), "{rendered}");
    }

    /// A status with one retained offender for every dropped element - `truncated` is `false`
    /// because nothing beyond the retained list was dropped.
    fn one_offender() -> CatalogLoadStatus {
        let mut counts = BTreeMap::new();
        counts.insert("unmapped_platform", 1);
        CatalogLoadStatus::with_offenders(
            1,
            counts,
            vec![SkippedElement::new(
                "urn:li:dataset:(urn:li:dataPlatform:odd,ds,PROD)",
                Some("odd".to_owned()),
                None,
                "unmapped_platform",
            )],
        )
    }

    #[test]
    fn the_human_rendering_names_the_urn_platform_and_reason() {
        let rendered = render_catalog_status(&one_offender(), false);
        assert!(rendered.starts_with("dropped 1 element(s)"), "{rendered}");
        assert!(
            rendered
                .contains("urn=urn:li:dataset:(urn:li:dataPlatform:odd,ds,PROD) platform=odd element=- reason=unmapped_platform"),
            "{rendered}"
        );
    }

    #[test]
    fn the_json_rendering_carries_the_same_fields_the_human_one_does() {
        let json = render_catalog_status(&one_offender(), true);
        let value: serde_json::Value = serde_json::from_str(&json).expect("--json is valid JSON");
        assert_eq!(value["total"], 1);
        assert_eq!(value["counts"]["unmapped_platform"], 1);
        assert_eq!(value["truncated"], false);
        let offender = &value["offenders"][0];
        assert_eq!(offender["urn"], "urn:li:dataset:(urn:li:dataPlatform:odd,ds,PROD)");
        assert_eq!(offender["platform"], "odd");
        assert_eq!(offender["element"], serde_json::Value::Null);
        assert_eq!(offender["reason"], "unmapped_platform");
    }

    #[test]
    fn more_dropped_than_retained_is_reported_as_truncated() {
        // The retained list is bounded by the producing adapter, so a status can carry a `total`
        // wider than its `offenders` - the one thing a reader must be told rather than left to
        // infer from a list it cannot otherwise tell is partial.
        let mut counts = BTreeMap::new();
        counts.insert("unmapped_platform", 5);
        let status = CatalogLoadStatus::with_offenders(
            5,
            counts,
            vec![SkippedElement::new("urn:one", None, None, "unmapped_platform")],
        );
        let json = render_catalog_status(&status, true);
        let value: serde_json::Value = serde_json::from_str(&json).expect("--json is valid JSON");
        assert_eq!(value["truncated"], true);
        let rendered = render_catalog_status(&status, false);
        assert!(
            rendered.contains("offenders (1 of 5 shown, grouped by reason):"),
            "{rendered}"
        );
    }

    /// `github.com/telekom/sutura#2152` part b: a rare reason with few retained offenders must
    /// still get its own group, shown in full, even alongside a common reason whose retention was
    /// truncated - grouping by reason is what keeps the rare one from being pushed out of the
    /// rendered list entirely.
    #[test]
    fn a_rare_reasons_group_is_shown_even_after_a_common_reasons_truncated_group() {
        let mut counts = BTreeMap::new();
        counts.insert("invalid_column", 50);
        counts.insert("duplicate_model", 1);
        let mut offenders: Vec<SkippedElement> = (0..5)
            .map(|i| SkippedElement::new(format!("urn:common:{i}"), None, None, "invalid_column"))
            .collect();
        offenders.push(SkippedElement::new("urn:rare:0", None, None, "duplicate_model"));
        let status = CatalogLoadStatus::with_offenders(51, counts, offenders);

        let rendered = render_catalog_status(&status, false);
        assert!(rendered.contains("invalid_column (5 of 50):"), "{rendered}");
        assert!(rendered.contains("duplicate_model (1 of 1):"), "{rendered}");
        assert!(rendered.contains("urn=urn:rare:0"), "{rendered}");

        let json = render_catalog_status(&status, true);
        let value: serde_json::Value = serde_json::from_str(&json).expect("--json is valid JSON");
        let offenders = value["offenders"].as_array().expect("offenders is an array");
        assert!(
            offenders.iter().any(|o| o["reason"] == "duplicate_model"),
            "the rare reason's offender must still be present in the JSON offenders list: {offenders:?}"
        );
    }
}
