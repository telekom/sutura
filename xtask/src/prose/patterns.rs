//! The phrases `check-prose` refuses, in one place.
//!
//! Matched case-insensitively, on word boundaries, across a line wrap, outside fenced code, HTML
//! comments and inline code spans. A trailing `*` accepts any ending (`delv*` is delve, delved,
//! delving). A curly apostrophe is read as a straight one.
//!
//! A phrase earns a line here only if it is filler a reader learns to skip and a search of the
//! gate's scope finds none today. One a page already uses is a rewrite job, not a rule, and a rule
//! a tree already breaks gets waved through.

pub(super) const PHRASES: &[&str] = &[
    "delv*",
    "worth noting",
    "worth mentioning",
    "worth pointing out",
    "in conclusion",
    "it's important to note",
    "it is important to note",
    "robust*",
    "leverag*",
    "cutting-edge",
    "state-of-the-art",
    "game-changer",
    "game changer",
    "holistic*",
    "synerg*",
    "moreover",
    "furthermore",
    "pivotal",
    "crucial",
    "meticulous*",
    "tapestry",
    "feel free to",
    "i hope this helps",
    "ever-evolving",
    "ever-changing",
    "testament to",
    "at the end of the day",
    "in today's",
    "deep dive",
    "dive into",
    "let's dive",
    "plays a crucial role",
    "plays a vital role",
    "digital landscape",
    "navigate the complexities",
    "unlock the power",
    "unlock the potential",
    "lightning-fast",
    "blazing fast",
    "blazing-fast",
];
