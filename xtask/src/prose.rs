//! Filler a reader learns to skip, refused in the Markdown a person reads.
//!
//! The phrases are a constant in [`patterns`], one list, so adding a phrase is one line and the bar
//! to enter is stated beside it.
//!
//! **What it holds:** a phrase on that list, or a list item or heading that opens with an emoji, in
//! prose. **What it does not:** meaning. A paraphrase of "it is worth noting" passes, a phrase used
//! as a quotation fails (reword it or quote it in a code span), and a page that is wordy in plain
//! words is a review finding. A match is per phrase across a line wrap, so a phrase split over a
//! blank line is read as one.
//!
//! Scope is every tracked `.md` file except the trees whose bytes are somebody else's - generated
//! pages (`docs/api/`, and any page whose first lines say "do not edit", the changelog among them),
//! `vendor/` and the vendored prose [`crate::text`] already exempts from its em-dash rule. A page
//! under a `catalog/` directory is a semantic catalog: its leading `---` front matter holds
//! identifiers such as `leverage_ratio`, so that block is blanked and the body is judged. A page
//! whose front matter never closes is judged whole.

use std::path::Path;

use regex::{Regex, RegexSet};

use crate::repo;
use crate::{Verdict, markdown, text};

mod patterns;

/// A list item or heading whose first character is a pictograph, which is what Unicode calls
/// `Extended_Pictographic`: the emoji, and also the copyright, registered and trademark signs. The
/// plain check mark U+2713 is text, not in that set, and passes.
const EMOJI_OPENER: &str = r"(?m)^[ \t>]*(?:[-*+]|\d+[.)]|#{1,6})[ \t]+\p{Extended_Pictographic}";

const EMOJI_FINDING: &str = "a list item or heading that opens with an emoji";

/// Generated pages and third-party trees, which this repo does not word.
const NOT_OURS: &[&str] = &["docs/api/", "vendor/"];

/// A file this gate reads.
fn markdown_page(rel: &str) -> bool {
    Path::new(rel).extension().is_some_and(|extension| extension == "md")
        && !NOT_OURS.iter().any(|prefix| rel.starts_with(prefix))
        && !text::is_vendored_prose(rel)
}

/// Is this a semantic catalog page, whose front matter holds identifiers?
fn is_catalog(rel: &str) -> bool {
    rel.starts_with("catalog/") || rel.contains("/catalog/")
}

/// The page with a leading `---` block blanked, line for line, so a line number is still true.
fn without_front_matter(page: &str) -> String {
    let lines: Vec<&str> = page.lines().collect();
    let closes = (lines.first() == Some(&"---"))
        .then(|| lines.iter().skip(1).position(|line| *line == "---"))
        .flatten();
    let Some(close) = closes else {
        return String::from(page);
    };
    lines
        .iter()
        .enumerate()
        .map(|(at, line)| if at <= close.saturating_add(1) { "" } else { *line })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One refusal rule: what it is called in a finding, and what it matches.
struct Rule {
    entry: &'static str,
    regex: Regex,
}

/// Every rule, and one set over the same patterns that says which of them a page can trip.
///
/// The set is a single pass per page, so a page holding nothing costs one scan rather than one per
/// phrase; only a rule the set names is run again to find where.
struct Rules {
    rules: Vec<Rule>,
    set: RegexSet,
}

fn compile(phrases: &[&'static str]) -> Result<Rules, String> {
    let mut rules = Vec::new();
    for entry in phrases {
        let (stem, phrase) = entry.strip_suffix('*').map_or((false, *entry), |rest| (true, rest));
        let words: Vec<String> = phrase.split(' ').map(regex::escape).collect();
        let tail = if stem { r"\w*" } else { "" };
        let pattern = format!(r"(?i)\b{}{tail}\b", words.join(r"\s+"));
        let regex = Regex::new(&pattern).map_err(|why| format!("`{entry}` is not a pattern: {why}"))?;
        rules.push(Rule { entry, regex });
    }
    if rules.is_empty() {
        return Err(String::from("the phrase list is empty, so this gate would refuse nothing"));
    }
    let emoji = Regex::new(EMOJI_OPENER).map_err(|why| format!("the emoji rule is not a pattern: {why}"))?;
    rules.push(Rule {
        entry: EMOJI_FINDING,
        regex: emoji,
    });
    let set = RegexSet::new(rules.iter().map(|rule| rule.regex.as_str())).map_err(|why| why.to_string())?;
    Ok(Rules { rules, set })
}

/// One refusal, with the line it starts on.
struct Finding {
    line: usize,
    what: String,
}

fn line_of(text: &str, offset: usize) -> usize {
    text.get(..offset)
        .map_or(1, |before| before.matches('\n').count().saturating_add(1))
}

/// Every refusal in one page. `Err` is a page that cannot be told apart from its code.
fn findings(page: &str, rules: &Rules, front_matter: bool) -> Result<Vec<Finding>, markdown::Unlexable> {
    let blanked;
    let page = if front_matter {
        blanked = without_front_matter(page);
        &blanked
    } else {
        page
    };
    let lines = markdown::prose(page)?;
    let read = lines.join("\n").replace('\u{2019}', "'");
    let mut found = Vec::new();
    for index in rules.set.matches(&read) {
        let Some(Rule { entry, regex }) = rules.rules.get(index) else {
            continue;
        };
        for hit in regex.find_iter(&read) {
            let what = if *entry == EMOJI_FINDING {
                String::from(EMOJI_FINDING)
            } else {
                format!(
                    "`{}` (pattern `{entry}`)",
                    hit.as_str().split_whitespace().collect::<Vec<_>>().join(" ")
                )
            };
            found.push(Finding {
                line: line_of(&read, hit.start()),
                what,
            });
        }
    }
    found.sort_by_key(|finding| finding.line);
    Ok(found)
}

pub(crate) fn run(_args: &[String]) -> Verdict {
    let rules = match compile(patterns::PHRASES) {
        Ok(rules) => rules,
        Err(why) => {
            eprintln!("xtask check-prose: FAILED - {why}");
            return Verdict::Fail;
        }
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
        match findings(&page, &rules, is_catalog(rel)) {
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
            patterns::PHRASES.len(),
            inspected.verdict()
        );
        return Verdict::Pass;
    }
    eprintln!("xtask check-prose: FAILED");
    for (place, what) in &offenders {
        eprintln!("  {place}: {what}");
    }
    eprintln!();
    eprintln!("Say the plain thing, or quote the phrase in a code span. The list is xtask/src/prose/patterns.rs.");
    Verdict::Fail
}
