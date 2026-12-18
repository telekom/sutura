//! The jobs of `ci.yml` that hold a write scope are the two the comments name.
//!
//! A pull request reaches `ci.yml`, so a write scope on any of its jobs is reachable from one. Two jobs
//! hold one, both on purpose: `crap-comment` posts a comment and `cancel-on-fast-gate-failure` cancels a
//! run. Prose said for a while that the first was the only one, which stopped being true when the second
//! was added. This keeps the list exact in both directions: a new write scope, a `write-all`, a
//! workflow-level grant, a quoted `write`, or a listed job that lost its scope is a refusal that names it.
//!
//! **Limit:** this reads `ci.yml` only. The write scopes of other workflows, and whether a pull request
//! can start them, are argued in `docs/crap.md` and held by review.

use crate::workflows::step;

/// (job, scope), sorted.
const WRITERS: [(&str, &str); 2] = [("cancel-on-fast-gate-failure", "actions"), ("crap-comment", "pull-requests")];

/// The value of a `scope: value` line, without its comment or its quotes.
fn entry(line: &str) -> Option<(&str, &str)> {
    let (scope, value) = line.split('#').next()?.split_once(':')?;
    Some((scope.trim().trim_matches(['\'', '"']), value.trim().trim_matches(['\'', '"'])))
}

/// What a `permissions:` header and the indented lines under it grant as `write`: the scopes written
/// out, and `*` for a one-line `permissions: write-all` or `{ contents: write }`.
fn grants<'a>(header: &str, body: impl Iterator<Item = &'a str>, indent: &str) -> Vec<String> {
    let mut found = Vec::new();
    if entry(header).is_some_and(|(_, value)| value.contains("write")) {
        found.push(String::from("*"));
    }
    for (scope, value) in body
        .take_while(|line| line.trim().is_empty() || line.starts_with(indent))
        .filter_map(entry)
    {
        if value.starts_with("write") {
            found.push(String::from(scope));
        }
    }
    found
}

/// Every (job, scope) holding `write`, `write-all` as the scope `*`, and the workflow-level grants as `-`.
fn holders(ci: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut top = ci.lines().skip_while(|line| !line.starts_with("permissions:"));
    if let Some(header) = top.next() {
        for scope in grants(header, top, "  ") {
            found.push((String::from("-"), scope));
        }
    }
    for (_, job) in super::job_ids(ci) {
        let lines = step::job(ci, &job).unwrap_or_default();
        let mut block = lines.into_iter().skip_while(|line| !line.starts_with("    permissions:"));
        let Some(header) = block.next() else { continue };
        for scope in grants(header, block, "      ") {
            found.push((job.clone(), scope));
        }
    }
    found.sort();
    found
}

pub(super) fn check(ci: &str) -> Vec<String> {
    let found = holders(ci);
    let expected: Vec<(String, String)> = WRITERS
        .iter()
        .map(|(job, scope)| (String::from(*job), String::from(*scope)))
        .collect();
    if found == expected {
        return Vec::new();
    }
    let show = |list: &[(String, String)]| {
        list.iter()
            .map(|(job, scope)| format!("{job}: {scope}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    vec![format!(
        "write-scope rule: ci.yml's write scopes are [{}] and must be exactly [{}] - a pull request reaches every job here, so a new one \
         is a decision: add it to WRITERS in xtask/src/workflows/aggregate_inputs/write_scopes.rs and to the sentences in ci.yml and docs/crap.md",
        show(&found),
        show(&expected)
    )]
}

#[cfg(test)]
mod tests {
    use super::check;

    fn committed() -> String {
        let root = crate::repo::root().expect("repository root");
        std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml")
    }

    fn refused(ci: &str) {
        let found = check(ci);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn the_committed_workflow_holds_exactly_the_two_listed_scopes() {
        assert_eq!(check(&committed()), Vec::<String>::new());
    }

    #[test]
    fn a_third_scope_a_write_all_a_workflow_grant_or_a_lost_scope_is_refused() {
        let ci = committed();
        let swap = |before: &str, after: &str| {
            assert_eq!(ci.matches(before).count(), 1, "{before}");
            ci.replacen(before, after, 1)
        };
        refused(&swap(
            "      actions: write # cancel this run\n",
            "      actions: write # cancel this run\n      contents: write\n",
        ));
        refused(&swap("      pull-requests: write\n", "      pull-requests: read\n"));
        refused(&swap("      actions: write # cancel this run\n", "      actions: read\n"));
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions:\n  contents: read\n  packages: write\n",
        ));
        refused(&swap("  classify:\n", "  classify:\n    permissions: write-all\n"));
    }

    #[test]
    fn every_spelling_of_a_workflow_level_or_quoted_grant_is_refused() {
        let ci = committed();
        let swap = |before: &str, after: &str| {
            assert_eq!(ci.matches(before).count(), 1, "{before}");
            ci.replacen(before, after, 1)
        };
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions: write-all\n  contents: read\n",
        ));
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions: # grants\n  contents: read\n  packages: write\n",
        ));
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions:\n  contents: read\n  packages: 'write'\n",
        ));
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions:\n  contents: read\n  \"packages\": \"write\"\n",
        ));
        refused(&swap(
            "      actions: write # cancel this run\n",
            "      actions: write # cancel this run\n      contents: 'write'\n",
        ));
        refused(&swap(
            "permissions:\n  contents: read\n",
            "permissions: { contents: write }\n",
        ));
        refused(&swap(
            "  classify:\n",
            "  classify:\n    permissions: # grants\n      contents: \"write\"\n",
        ));
    }
}
