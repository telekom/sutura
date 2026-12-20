#![forbid(unsafe_code)]
//! `check-prose` refuses a filler phrase or an emoji bullet in a Markdown page, through the real
//! binary, and reads nothing it is not meant to.
//!
//! A dedicated `tests/` target, so `just causality` can run it against the base tree: the base
//! binary has no such task, so every cell below is red there.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A fresh fixture tree: the two root markers `repo::root` looks for, a `README.md` the gate
/// anchors on, and the given `(path, text)` pages.
fn tree(case: &str, pages: &[(&str, &str)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-prose-{case}-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing a stale fixture");
    }
    std::fs::create_dir_all(&root).expect("the fixture root");
    for (rel, text) in [
        ("flake.nix", "{ }\n"),
        ("Cargo.toml", "[workspace]\nmembers = []\n"),
        ("README.md", "# Title\n\nPlain words.\n"),
    ]
    .iter()
    .chain(pages)
    {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a fixture path has a parent")).expect("a fixture directory");
        std::fs::write(path, text).expect("a fixture file");
    }
    root
}

fn check_prose(root: &Path) -> (Output, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("check-prose")
        .current_dir(root)
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("execute the real xtask binary");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output, said)
}

fn refused(case: &str, page: &str, names: &str) {
    let root = tree(case, &[("docs/page.md", page)]);
    let (output, said) = check_prose(&root);
    assert_eq!(output.status.code(), Some(1), "{case}: {said}");
    assert!(said.contains(names), "{case}: {said}");
}

fn accepted(case: &str, pages: &[(&str, &str)]) {
    let (output, said) = check_prose(&tree(case, pages));
    assert!(output.status.success(), "{case}: {said}");
}

#[test]
fn plain_prose_is_clean_and_counted() {
    let root = tree("clean", &[("docs/page.md", "# Page\n\nSay the plain thing.\n")]);
    let (output, said) = check_prose(&root);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("2 of "), "both pages were judged: {said}");
}

#[test]
fn a_filler_phrase_is_refused_naming_the_page_the_line_and_the_pattern() {
    refused(
        "phrase",
        "# Page\n\nIt is worth noting that the cache is warm.\n",
        "docs/page.md:3",
    );
    refused("phrase-name", "# Page\n\nA robust cache.\n", "pattern `robust*`");
}

#[test]
fn a_stem_pattern_takes_every_ending_and_any_case() {
    refused("stem", "# Page\n\nThe guide is Delving into it.\n", "`Delving`");
}

#[test]
fn a_phrase_split_across_a_line_wrap_or_spelt_with_a_curly_apostrophe_is_refused() {
    refused("wrap", "# Page\n\nThis is worth\nnoting for later.\n", "docs/page.md:3");
    refused("curly", "# Page\n\nIt\u{2019}s important to note this.\n", "docs/page.md:3");
}

#[test]
fn an_emoji_bullet_or_heading_is_refused_and_an_emoji_mid_sentence_is_not() {
    refused("bullet", "# Page\n\n- \u{2705} Done\n", "opens with an emoji");
    refused("heading", "# \u{1F680} Page\n", "opens with an emoji");
    accepted("mid", &[("docs/page.md", "# Page\n\nShip it \u{1F680} today.\n")]);
}

#[test]
fn an_emoji_after_an_ordered_marker_or_a_quote_marker_is_refused() {
    refused("ordered", "# Page\n\n1. \u{2705} x\n", "opens with an emoji");
    refused("quoted-bullet", "# Page\n\n> - \u{2705} x\n", "opens with an emoji");
    refused("pictograph", "# Page\n\n- \u{26A1} x\n", "opens with an emoji");
}

#[test]
fn a_phrase_ending_a_longer_word_is_not_the_phrase() {
    accepted("inside", &[("docs/page.md", "# Page\n\nWe skydive into the water.\n")]);
    refused("whole", "# Page\n\nWe dive into the water.\n", "pattern `dive into`");
}

#[test]
fn the_semantic_catalogs_are_not_prose() {
    accepted(
        "catalog",
        &[
            ("examples/a/catalog/metrics/m.md", "---\nname: leverage_ratio\n---\n"),
            ("catalog/models/m.md", "---\nname: leverage_ratio\n---\n"),
        ],
    );
}

#[test]
fn a_phrase_in_code_is_quoted_not_written_and_a_word_inside_another_is_not_a_match() {
    accepted(
        "quoted",
        &[(
            "docs/page.md",
            "# Page\n\nThe list bans `moreover`.\n\n```text\nfurthermore\n```\n\n<!-- crucial -->\n\nA pivotalis is not a word.\n",
        )],
    );
}

#[test]
fn generated_and_vendored_pages_are_not_read() {
    accepted(
        "exempt",
        &[
            ("docs/api/page.md", "Moreover, robust.\n"),
            ("vendor/crate/README.md", "Moreover, robust.\n"),
            (".agents/skill-library/a/SKILL.md", "Moreover, robust.\n"),
            ("CHANGELOG.md", "Generated by a tool. Do not edit by hand.\n\nrobust\n"),
        ],
    );
}

#[test]
fn a_page_with_a_fence_that_never_closes_is_refused_rather_than_half_read() {
    refused(
        "fence",
        "# Page\n\n```text\nnever closed\n",
        "fence that no later line closes",
    );
}
