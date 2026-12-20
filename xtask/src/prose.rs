//! Filler a reader learns to skip, refused in the Markdown a person reads.
//!
//! The phrases are data in `xtask/prose-patterns.txt`, compiled in with `include_str!` so the gate
//! needs no file the sandbox might not have. One list, so adding a phrase is one line and the
//! reason for the bar to enter is stated beside it.
//!
//! **What it holds:** a phrase on that list, or a list item or heading that opens with an emoji, in
//! prose. **What it does not:** meaning. A paraphrase of "it is worth noting" passes, a phrase used
//! as a quotation fails (reword it or quote it in a code span), and a page that is wordy in plain
//! words is a review finding. A match is per phrase across a line wrap, so a phrase split over a
//! blank line is read as one.
//!
//! Scope is every tracked `.md` file except the trees whose bytes are somebody else's - generated
//! pages (`docs/api/`, and any page whose first lines say "do not edit", the changelog among them),
//! `vendor/`, and the vendored prose [`crate::text`] already exempts from its em-dash rule.

use std::path::Path;

use regex::Regex;

use crate::repo;
use crate::{Verdict, markdown, text};

const PATTERNS: &str = include_str!("../prose-patterns.txt");

/// A list item or heading whose first character is a pictograph or a status symbol.
const EMOJI_OPENER: &str = r"^[ \t>]*(?:[-*+]|\d+[.)]|#{1,6})[ \t]+[\x{1F300}-\x{1FAFF}\x{2705}\x{274C}\x{2728}\x{2B50}\x{2757}\x{26A0}\x{2714}\x{2716}]";

/// Generated pages and third-party trees, which this repo does not word.
const NOT_OURS: &[&str] = &["docs/api/", "vendor/"];

/// A file this gate reads.
fn markdown_page(rel: &str) -> bool {
    Path::new(rel).extension().is_some_and(|extension| extension == "md")
        && !NOT_OURS.iter().any(|prefix| rel.starts_with(prefix))
        && !text::is_vendored_prose(rel)
}

/// A phrase as the data file wrote it, and the pattern it compiles to.
struct Pattern {
    entry: String,
    regex: Regex,
}

/// One refusal, with the line it starts on.
struct Finding {
    line: usize,
    what: String,
}

/// Every pattern compiled, or the line of the one that is not a pattern.
fn compile(source: &str) -> Result<Vec<Pattern>, String> {
    let mut compiled = Vec::new();
    for entry in source.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (stem, phrase) = entry.strip_suffix('*').map_or((false, entry), |rest| (true, rest));
        let words: Vec<String> = phrase.split(' ').map(regex::escape).collect();
        let tail = if stem { r"\w*" } else { "" };
        let pattern = format!(r"(?i)\b{}{tail}\b", words.join(r"\s+"));
        let regex = Regex::new(&pattern).map_err(|why| format!("`{entry}` is not a pattern: {why}"))?;
        compiled.push(Pattern {
            entry: String::from(entry),
            regex,
        });
    }
    if compiled.is_empty() {
        return Err(String::from(
            "prose-patterns.txt names no pattern, so this gate would refuse nothing",
        ));
    }
    Ok(compiled)
}

fn line_of(text: &str, offset: usize) -> usize {
    text.get(..offset)
        .map_or(1, |before| before.matches('\n').count().saturating_add(1))
}

/// Every refusal in one page. `Err` is a page that cannot be told apart from its code.
fn findings(page: &str, patterns: &[Pattern], emoji: &Regex) -> Result<Vec<Finding>, markdown::Unlexable> {
    let lines = markdown::prose(page)?;
    let read = lines.join("\n").replace('\u{2019}', "'");
    let mut found = Vec::new();
    for Pattern { entry, regex } in patterns {
        for hit in regex.find_iter(&read) {
            found.push(Finding {
                line: line_of(&read, hit.start()),
                what: format!("`{}` (pattern `{entry}`)", hit.as_str()),
            });
        }
    }
    for hit in emoji.find_iter(&read) {
        found.push(Finding {
            line: line_of(&read, hit.start()),
            what: String::from("a list item or heading that opens with an emoji"),
        });
    }
    found.sort_by_key(|finding| finding.line);
    Ok(found)
}

pub(crate) fn run(_args: &[String]) -> Verdict {
    let patterns = match compile(PATTERNS) {
        Ok(patterns) => patterns,
        Err(why) => {
            eprintln!("xtask check-prose: FAILED - {why}");
            return Verdict::Fail;
        }
    };
    let Ok(emoji) = Regex::new(&format!("(?m){EMOJI_OPENER}")) else {
        eprintln!("xtask check-prose: FAILED - the emoji rule is not a pattern");
        return Verdict::Fail;
    };
    let census = match repo::all_files() {
        Ok(census) => census,
        Err(why) => {
            eprintln!("xtask check-prose: FAILED - {}", why.describe());
            return Verdict::Fail;
        }
    };

    let mut offenders: Vec<(String, String)> = Vec::new();
    let scope: repo::Scope = markdown_page;
    let inspected = census.inspect(&["README.md"], scope, |rel, bytes| {
        let page = String::from_utf8_lossy(bytes);
        if text::is_generated(&page) {
            return;
        }
        match findings(&page, &patterns, &emoji) {
            Ok(found) => {
                for finding in found {
                    offenders.push((format!("{rel}:{}", finding.line), finding.what));
                }
            }
            Err(why) => offenders.push((String::from(rel), why.to_string())),
        }
    });
    let inspected = match inspected {
        Ok(inspected) => inspected,
        Err(why) => {
            eprintln!("xtask check-prose: FAILED - {}", why.describe());
            return Verdict::Fail;
        }
    };

    if offenders.is_empty() {
        println!(
            "xtask check-prose: ok - {} pattern(s) over Markdown; {}",
            patterns.len(),
            inspected.verdict()
        );
        return Verdict::Pass;
    }
    eprintln!("xtask check-prose: FAILED");
    for (place, what) in &offenders {
        eprintln!("  {place}: {what}");
    }
    eprintln!();
    eprintln!("Say the plain thing, or quote the phrase in a code span. The list is xtask/prose-patterns.txt.");
    Verdict::Fail
}
