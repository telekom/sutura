//! A shared "include whole items up to a byte budget, name the rest" selector.
//!
//! The same skip-and-continue shape is needed in four places that do not share a crate: the MCP
//! system prompt's physical-schema section (`prompt::physical_schema`), `sutura-mcp`'s
//! `describe_catalog` result (both its metrics and its physical models), and `sutura-http`'s
//! `CatalogBody`. One definition here, rather than four hand-rolled loops that drift apart.

/// `fill_to_budget`'s result.
///
/// The items it kept whole, a descriptor of the first `max_omitted` it left out (a plain name, or -
/// where a caller needs more than a name to read an item back - a small struct of its own), and the
/// true count left out (which may exceed that list's length).
pub type Budgeted<T, N = String> = (Vec<T>, Vec<N>, usize);

/// Packs `items` into `budget` bytes of `cost`, in iteration order.
///
/// The first item is always included, even alone over budget - a budget no single item fits under
/// must never yield an empty result, which would read as "this deployment defines nothing" rather
/// than "ask for one by name". Every item after that is included only while the running total still
/// fits; an item that does not fit is never truncated - it is named, by `name`, in the second
/// returned list. Only the first `max_omitted` such descriptors are kept, so the omission list is
/// itself bounded; the third return value is the TRUE number omitted, which can exceed that list's
/// length once that cap is reached.
///
/// `name` is generic in its return type rather than fixed to `String`: a metric's own omission entry
/// needs its model riding along to stay reachable by `describe_catalog(metric: ...)` without a
/// second lookup, so a caller filling a metrics pool returns a small `{metric, model}` struct here
/// instead of a pre-formatted string. Whatever `name` returns, [`omission_reserve`] must be handed
/// the SAME per-item `entry_cost` this function would charge an omitted item, so the budget handed
/// in already set enough aside for a full omission list of that shape - this function itself does
/// not know or check that.
pub fn fill_to_budget<T, N>(
    items: impl IntoIterator<Item = T>,
    budget: usize,
    max_omitted: usize,
    mut cost: impl FnMut(&T) -> usize,
    mut name: impl FnMut(&T) -> N,
) -> Budgeted<T, N> {
    let mut included = Vec::new();
    let mut omitted_names = Vec::new();
    let mut omitted_count = 0_usize;
    let mut used = 0_usize;
    for item in items {
        let size = cost(&item);
        if !included.is_empty() && used.saturating_add(size) > budget {
            omitted_count += 1;
            if omitted_names.len() < max_omitted {
                omitted_names.push(name(&item));
            }
            continue;
        }
        used = used.saturating_add(size);
        included.push(item);
    }
    (included, omitted_names, omitted_count)
}

/// The byte budget a catalog listing - the system prompt's physical schema section, or either
/// transport's `describe_catalog`/`CatalogBody` metrics and physical models - holds its items to.
///
/// **Measured, not guessed.** The shipped `examples/single-player` catalog (11 metrics, two models,
/// the glossary/caveat/example knowledge the README ships) renders to 67253 bytes through this same
/// code path with no cap in effect, measured directly against `crates/sutura-app/src/prompt.rs`'s
/// `render` at `github.com/telekom/sutura#2071`. An earlier version of this bound was 64 KiB,
/// borrowed by analogy from an unrelated 240538-byte planner measurement
/// (`github.com/telekom/sutura#2071`'s second ask) rather than from this document's own fixed cost;
/// at 64 KiB the example's own system prompt silently dropped one metric's whole section (keeping
/// only its name in the omission list), which is exactly the failure this bound exists to prevent
/// for an ordinarily authored catalog. 128 KiB is roughly 1.9x the measured 67253 bytes - enough
/// headroom that a normal catalog growing by a few more metrics still reaches the agent complete -
/// while staying far short of the 1 MiB planner bound, so a listing that still crosses this one is
/// the deployment-scale case this budget is for, not an ordinarily sized one.
///
/// **One shared budget per whole agent-facing result, spent in sequence - never one per pool.**
/// Each call site first measures its FIXED parts (the notice, the knowledge section, the operator's
/// instructions, the provenance trailer - on `sutura-mcp` counted once per half the result carries,
/// since the structured and the text half both pay for them independently), subtracts that from
/// `MAX_CATALOG_LISTING_BYTES`, then hands what remains to the metrics pool's own `fill_to_budget`
/// call, then hands what metrics did not spend to the physical-models pool's call. No interleaving
/// is needed for this: the pools are still walked one after another, only the budget each is handed
/// is `remaining_after_the_previous_pool` rather than a fresh budget every time, so the whole result
/// - fixed parts plus every pool - never exceeds this one bound.
///
/// **The limit:** the spend order is fixed (metrics always get first claim on what is left after
/// the fixed parts, models get what metrics did not spend), so a result with an enormous metric
/// vocabulary and a small physical schema can still omit models it would have carried whole had the
/// pools been budgeted the other way around. `model`/`metric` narrows the metrics pool to what one
/// name needs and sidesteps this ordering entirely.
pub const MAX_CATALOG_LISTING_BYTES: usize = 128 * 1024;

/// Shared byte allowance for the names-index envelope.
///
/// Entry costs include both MCP representations so transports page the same entries.
pub const NAMES_INDEX_ENVELOPE_RESERVE: usize = 2048;

/// The bytes `value` serialises to, counted as they are written and never held; 0 for one that does
/// not serialise, which is what a listing's budget has always charged it.
pub fn json_len(value: &impl serde::Serialize) -> usize {
    struct Counting(usize);
    impl std::io::Write for Counting {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len());
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counting = Counting(0);
    serde_json::to_writer(&mut counting, value).map_or(0, |()| counting.0)
}

fn json_string_content_len(value: &str) -> usize {
    value
        .chars()
        .map(|character| match character {
            '"' | '\\' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            character if character <= '\u{1f}' => 6,
            character => character.len_utf8(),
        })
        .sum()
}

/// One shared page policy for the HTTP and agent-facing names indexes.
pub type NamesIndexPage<'a> = (
    Vec<&'a sutura_domain::catalog::Model>,
    Vec<&'a sutura_domain::catalog::Metric>,
    Option<NamesCursor>,
);

/// Applies the common names-index cursor and byte-budget rules.
pub fn names_index_page<'a>(
    models: impl Iterator<Item = &'a sutura_domain::catalog::Model>,
    metrics: impl Iterator<Item = &'a sutura_domain::catalog::Metric>,
    after: Option<&str>,
    model_prefix: Option<&str>,
) -> Result<NamesIndexPage<'a>, MalformedNamesCursor> {
    let cursor = after.map(NamesCursor::parse).transpose()?;
    let budget = MAX_CATALOG_LISTING_BYTES.saturating_sub(NAMES_INDEX_ENVELOPE_RESERVE);
    let model_after = match &cursor {
        Some(NamesCursor::Model(name)) => Some(name.as_str()),
        _ => None,
    };
    let walk_models = !matches!(&cursor, Some(NamesCursor::Metric(_)));
    let candidates = if walk_models {
        models
            .filter(|model| model_prefix.is_none_or(|prefix| model.name().as_str().starts_with(prefix)))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let model_cost = |model: &&sutura_domain::catalog::Model| {
        let name = model.name().as_str();
        let table = model.table().to_string();
        let structured = 23 + json_string_content_len(name) + json_string_content_len(&table);
        let table_text_len = if model.metadata_name().is_some() {
            format!("{table:?}").len()
        } else {
            table.len()
        };
        structured + name.len() + table_text_len + 12
    };
    let (model_page, models_spent, models_next) = page(candidates.into_iter(), model_after, None, budget, model_cost, |model| {
        model.name().as_str()
    });
    let metric_after = match &cursor {
        Some(NamesCursor::Metric(name)) => Some(name.as_str()),
        _ => None,
    };
    let metric_candidates = if models_next.is_none() {
        metrics
            .filter(|metric| model_prefix.is_none_or(|prefix| metric.model().as_str().starts_with(prefix)))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let metric_cost = |metric: &&sutura_domain::catalog::Metric| {
        let name = metric.name().as_str();
        let model = metric.model().as_str();
        let structured = 23 + json_string_content_len(name) + json_string_content_len(model);
        structured + name.len() + model.len() + 12
    };
    let metric_budget = budget.saturating_sub(models_spent);
    let first_metric_does_not_fit = models_spent > 0
        && metric_candidates
            .first()
            .is_some_and(|metric| metric_cost(metric) > metric_budget);
    let (metric_page, metrics_next) = if first_metric_does_not_fit {
        (Vec::new(), Some(String::new()))
    } else {
        paged_names(
            metric_candidates.into_iter(),
            metric_after,
            None,
            metric_budget,
            metric_cost,
            |metric| metric.name().as_str(),
        )
    };
    let next = match (models_next, metrics_next) {
        (Some(name), _) => Some(NamesCursor::Model(name)),
        (None, Some(name)) => Some(NamesCursor::Metric(name)),
        (None, None) => None,
    };
    Ok((model_page, metric_page, next))
}

/// How many omitted names a listing keeps before it stops naming them and states the count instead.
pub const MAX_OMITTED_NAMES: usize = 200;

/// Fixed bytes an omission list's own scaffolding costs, independent of how many entries end up in
/// it - the lead-in sentence, the byte bound quoted back into it, the trailing remedy sentence, or
/// (structured) the `omitted_*_more` field's own key and digits - plus whatever OTHER fixed bytes a
/// call site's own rendering adds around a pool that this module never sees and so cannot measure:
/// a structured half's own unchanging JSON keys (`"metrics":`, `"omitted_metrics":`, the braces and
/// commas around them) and a text half's trailing sentence are both paid out of this one reserve
/// too, not a reserve of their own. One generous constant rather than a measurement of each call
/// site's own wording: that wording is free to change without this reserve drifting out from under
/// it, and every call site's actual total - header, keys and trailer together - is comfortably
/// under it, which the over-budget total-size tests in each call site's module hold to directly.
const OMISSION_HEADER_RESERVE: usize = 512;

/// Sizes an omission-list reserve from the REAL candidates that might end up in it, never from a
/// worst-case identifier length.
///
/// The previous version reserved as though every one of up to [`MAX_OMITTED_NAMES`] entries were
/// [`sutura_domain::model::MAX_IDENTIFIER_LEN`] bytes long, win or lose - 32112 bytes for a
/// two-identifier metric entry, held back on EVERY call regardless of how many metrics a catalog
/// actually defines or how long their names are, doubled again on `sutura-mcp`'s two halves. A
/// deployment the size of `examples/single-player` (11 metrics) could lose most of its listing to
/// that reserve alone before a single metric ever crossed the real bound
/// (`github.com/telekom/sutura#2081`'s review).
///
/// `entry_cost(item)` must be the SAME cost a later omission note charges for naming `item` -
/// the text line, the structured object, or (on a transport that renders both) their sum - never
/// `item`'s own full content cost. Only the `min(MAX_OMITTED_NAMES, candidates.len() - 1)` LARGEST
/// such costs are summed: at most `candidates.len() - 1` of `candidates` can ever be omitted (the
/// first item is always included, even alone over budget - see `fill_to_budget`), and the list
/// itself never names more than [`MAX_OMITTED_NAMES`], so reserving for more than that covers an
/// omission that can never happen.
///
/// **Reserved from a pool's budget BEFORE `fill_to_budget` is called, never after.**
/// `fill_to_budget` only learns an omission list's real size once it has decided what did not fit,
/// so a budget that did not set this aside up front could let included content plus the note
/// describing what got left out cross [`MAX_CATALOG_LISTING_BYTES`] together, even with the
/// included content alone safely under it - which is exactly how a result could overshoot this
/// bound by tens of kilobytes before this reserve existed (`github.com/telekom/sutura#2071`).
pub fn omission_reserve<T>(candidates: &[T], mut entry_cost: impl FnMut(&T) -> usize) -> usize {
    let max_omittable = candidates.len().saturating_sub(1).min(MAX_OMITTED_NAMES);
    if max_omittable == 0 {
        return OMISSION_HEADER_RESERVE;
    }
    let mut costs: Vec<usize> = candidates.iter().map(&mut entry_cost).collect();
    costs.sort_unstable_by(|left, right| right.cmp(left));
    OMISSION_HEADER_RESERVE + costs.into_iter().take(max_omittable).sum::<usize>()
}

/// A page of names plus the cursor to resume from, `None` once the index is exhausted - see
/// [`paged_names`].
pub type PagedNames<T> = (Vec<T>, Option<String>);

/// Pages a caller-visible, sorted name set behind a `names`-only index.
///
/// The mechanism that keeps every item reachable once a listing's own `MAX_OMITTED_NAMES`-capped
/// omission list cannot name all of them (`github.com/telekom/sutura#2083`).
///
/// `items` is walked in order (the caller's own sort - typically a `BTreeMap`'s, so the same `after`
/// cursor means the same resume point across calls), filtered to names strictly greater than
/// `after` when given and, separately, to names starting with `prefix` when given, then packed into
/// `budget` bytes by `cost` as a prefix - the first candidate is always included even alone over
/// budget, so a budget too small for one item still yields that one
/// item rather than an empty page.
///
/// Returns the page plus a cursor: `Some(last included name)` once a candidate did not fit (there is
/// more to page through - call again with `after` set to it), `None` once every candidate that
/// matched `after`/`prefix` fit (the index is exhausted for that prefix). Unlike `fill_to_budget`'s
/// own omission list, no cap applies to how many PAGES this takes to exhaust an index - only to how
/// much one page may cost - so this closes the gap `fill_to_budget` alone leaves: an omission list
/// over `MAX_OMITTED_NAMES` names long still cannot name the rest, but a caller that pages with
/// `after` reaches every one of them.
pub fn paged_names<T, N>(
    items: impl Iterator<Item = T>,
    after: Option<&str>,
    prefix: Option<&str>,
    budget: usize,
    cost: impl Fn(&T) -> usize,
    name_of: impl Fn(&T) -> N,
) -> PagedNames<T>
where
    N: AsRef<str>,
{
    let (included, _, cursor) = page(items, after, prefix, budget, cost, name_of);
    (included, cursor)
}

/// A page, the bytes it was charged and the cursor to resume from.
type Page<T> = (Vec<T>, usize, Option<String>);

/// [`paged_names`]' page, cursor and the bytes the page was charged, each item's cost taken once.
fn page<T, N>(
    items: impl Iterator<Item = T>,
    after: Option<&str>,
    prefix: Option<&str>,
    budget: usize,
    cost: impl Fn(&T) -> usize,
    name_of: impl Fn(&T) -> N,
) -> Page<T>
where
    N: AsRef<str>,
{
    let candidates = items
        .filter(|item| prefix.is_none_or(|prefix| name_of(item).as_ref().starts_with(prefix)))
        .filter(|item| after.is_none_or(|after| name_of(item).as_ref() > after));
    let mut included = Vec::new();
    let mut used = 0_usize;
    for item in candidates {
        let size = cost(&item);
        if !included.is_empty() && used.saturating_add(size) > budget {
            let cursor = included.last().map(|item| name_of(item).as_ref().to_owned());
            return (included, used, cursor);
        }
        used = used.saturating_add(size);
        included.push(item);
    }
    (included, used, None)
}

/// A `names: true` listing's single paging cursor - ONE sequential walk, models then metrics, never
/// two independent ones.
///
/// `github.com/telekom/sutura#2083`'s review, round 3: a model-cursor-only and a metric-cursor-only
/// `after` kept producing their own edge bugs (a caller that only ever follows the metric cursor
/// could make the model half look finished when it was simply never walked; the metric half's
/// "first candidate always admitted" rule could fire on every call rather than once, overshooting
/// the bound) because the two halves could be addressed, and so paged, independently of one
/// another. One cursor naming which half AND where in it removes that independence: a caller only
/// ever holds the one cursor the previous page actually returned, there is no second `after` to
/// desynchronise from it.
///
/// Round 4: the models pool and the metrics pool are still two separate `fill_to_budget` calls
/// spending one shared, dwindling budget, so "first item always admitted" can still fire on the
/// metrics pool's own first call even when the models pool already spent part of the page - the
/// crossing page is handled explicitly by the caller (`sutura-mcp`'s `NamesIndexContent::of`):
/// when that would overshoot, it emits no metrics at all and resumes at `Metric(String::new())`,
/// the one deliberate empty-name sentinel meaning "the metric pool, from its very first entry,
/// with a full budget" - the sole name [`NamesCursor::parse`] admits as empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamesCursor {
    /// Resume the model half strictly after this model name.
    Model(String),
    /// The model half is exhausted; resume the metric half strictly after this metric name, or -
    /// only when the name is empty - from the metric half's very first entry.
    Metric(String),
}

/// `after` did not parse as a [`NamesCursor`].
///
/// Neither transport invents its own prefix scheme, so a caller handed one of these needs no
/// mechanism beyond `Display`/`parse` to round-trip it, and a hand-typed or truncated value is
/// refused rather than silently read as "the beginning".
#[derive(Debug, thiserror::Error)]
#[error("`after` must be a cursor this index itself returned (`model:<name>` or `metric:<name>`)")]
pub struct MalformedNamesCursor;

impl NamesCursor {
    /// Parses a cursor this module itself rendered, rejecting anything else.
    ///
    /// The name part after `model:` or `metric:` must itself be a valid identifier
    /// ([`sutura_domain::model::ModelName`]/[`sutura_domain::model::MetricName`] - the same shape
    /// check every identifier in this codebase is held to), with exactly one exception: an empty
    /// name after `metric:` is the deliberate "resume the metric pool from its first entry" sentinel
    /// a crossing page emits (see [`NamesCursor`]'s doc). An empty name after `model:`, or a string
    /// with neither prefix, is refused the same as any other malformed shape.
    pub fn parse(raw: &str) -> Result<Self, MalformedNamesCursor> {
        raw.strip_prefix("model:").map_or_else(
            || {
                raw.strip_prefix("metric:").map_or(Err(MalformedNamesCursor), |name| {
                    if name.is_empty() {
                        return Ok(Self::Metric(String::new()));
                    }
                    sutura_domain::model::MetricName::parse(name)
                        .map(|name| Self::Metric(name.as_str().to_owned()))
                        .map_err(|_invalid| MalformedNamesCursor)
                })
            },
            |name| {
                sutura_domain::model::ModelName::parse(name)
                    .map(|name| Self::Model(name.as_str().to_owned()))
                    .map_err(|_invalid| MalformedNamesCursor)
            },
        )
    }
}

impl std::fmt::Display for NamesCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Model(name) => write!(f, "model:{name}"),
            Self::Metric(name) => write!(f, "metric:{name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fill_to_budget, paged_names};

    #[test]
    fn the_first_item_is_never_omitted_even_alone_over_budget() {
        let (included, omitted, omitted_count) = fill_to_budget(vec![100_usize], 10, 10, |item| *item, usize::to_string);
        assert_eq!(included, vec![100]);
        assert_eq!(omitted, [] as [String; 0]);
        assert_eq!(omitted_count, 0);
    }

    #[test]
    fn items_past_the_budget_are_named_not_truncated() {
        let (included, omitted, omitted_count) = fill_to_budget(vec![5_usize, 5, 5], 8, 10, |item| *item, usize::to_string);
        assert_eq!(included, vec![5]);
        assert_eq!(omitted, vec!["5", "5"]);
        assert_eq!(omitted_count, 2);
    }

    #[test]
    fn the_omission_list_itself_is_capped_but_the_count_is_not() {
        let (included, omitted, omitted_count) = fill_to_budget(vec![5_usize, 1, 1, 1], 5, 1, |item| *item, usize::to_string);
        assert_eq!(included, vec![5]);
        assert_eq!(omitted, vec!["1"]);
        assert_eq!(omitted_count, 3);
    }

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("model_{index:04}")).collect()
    }

    #[test]
    fn paged_names_returns_a_cursor_only_while_more_remain() {
        let (page, cursor) = paged_names(names(5).into_iter(), None, None, 1000, |_| 10, String::clone);
        assert_eq!(page, names(5));
        assert_eq!(cursor, None, "every candidate fit - there is nothing left to page to");
    }

    #[test]
    fn paged_names_resumes_strictly_after_its_own_cursor() {
        let all = names(5);
        let (first, cursor) = paged_names(all.clone().into_iter(), None, None, 25, |_| 10, String::clone);
        assert_eq!(first, vec!["model_0000", "model_0001"]);
        let cursor = cursor.expect("two of five did not fit - a cursor must be returned");
        let (second, cursor) = paged_names(all.into_iter(), Some(&cursor), None, 25, |_| 10, String::clone);
        assert_eq!(second, vec!["model_0002", "model_0003"]);
        assert!(cursor.is_some(), "one name is still left past this page");
    }

    #[test]
    fn paged_names_walks_every_item_to_completion() {
        // Exhaust the small input domain, so a failed case is replayed by these loop values.
        for mask in 0_u8..16 {
            let all: Vec<_> = (0..4)
                .filter(|index| mask & (1 << index) != 0)
                .map(|index| format!("name_{index}"))
                .collect();
            for prefix in [None, Some("name_"), Some("name_2"), Some("absent")] {
                for after in [None, Some("name_0"), Some("name_2"), Some("zzz")] {
                    for budget in [0, 1, 3, 10] {
                        for costs in [0, 1, 3, 11] {
                            let expected: Vec<_> = all
                                .iter()
                                .filter(|name| {
                                    prefix.is_none_or(|prefix| name.starts_with(prefix))
                                        && after.is_none_or(|after| name.as_str() > after)
                                })
                                .cloned()
                                .collect();
                            let mut seen = Vec::new();
                            let mut cursor = after.map(str::to_owned);
                            let mut finished = false;
                            for _ in 0..=expected.len() {
                                let (page, next) = paged_names(
                                    all.iter(),
                                    cursor.as_deref(),
                                    prefix,
                                    budget,
                                    |name| costs + usize::from(name.ends_with(['1', '3'])),
                                    |name| name.as_str(),
                                );
                                if let Some(next) = &next {
                                    assert!(
                                        !page.is_empty(),
                                        "mask={mask} prefix={prefix:?} after={after:?} budget={budget} costs={costs}"
                                    );
                                    assert!(cursor.as_ref().is_none_or(|previous| next > previous));
                                }
                                seen.extend(page.into_iter().cloned());
                                cursor = next;
                                if cursor.is_none() {
                                    finished = true;
                                    break;
                                }
                            }
                            assert!(
                                finished,
                                "walk did not terminate: mask={mask} prefix={prefix:?} after={after:?} budget={budget} costs={costs}"
                            );
                            assert_eq!(
                                seen, expected,
                                "mask={mask} prefix={prefix:?} after={after:?} budget={budget} costs={costs}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn paged_names_honours_a_prefix_filter() {
        let items = vec!["orders_a".to_owned(), "customers_a".to_owned(), "orders_b".to_owned()];
        let (page, cursor) = paged_names(items.into_iter(), None, Some("orders_"), 1000, |_| 10, String::clone);
        assert_eq!(page, vec!["orders_a", "orders_b"]);
        assert_eq!(cursor, None);
    }

    use super::NamesCursor;

    #[test]
    fn a_names_cursor_round_trips_through_its_own_display_and_parse() {
        for cursor in [
            NamesCursor::Model("orders".to_owned()),
            NamesCursor::Metric("revenue".to_owned()),
            NamesCursor::Metric(String::new()),
        ] {
            let rendered = cursor.to_string();
            assert_eq!(NamesCursor::parse(&rendered).expect("its own rendering parses"), cursor);
        }
    }

    #[test]
    fn a_cursor_with_neither_prefix_is_refused() {
        NamesCursor::parse("orders").unwrap_err();
        NamesCursor::parse("").unwrap_err();
    }

    #[test]
    fn an_empty_model_name_is_refused_the_sentinel_is_metric_only() {
        NamesCursor::parse("model:").unwrap_err();
    }

    #[test]
    fn a_name_that_is_not_an_identifier_is_refused() {
        NamesCursor::parse("model:1st_orders").unwrap_err();
        NamesCursor::parse("metric:not an identifier!!").unwrap_err();
    }
}

#[cfg(test)]
mod names_pin;
