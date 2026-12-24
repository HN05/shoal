use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::review_sync::ReviewPart;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Entry {
    pub(crate) fingerprint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) author: String,
    /// Only the read that made the entry says, since only a new reading
    /// of the entry is tested against it.
    #[serde(skip)]
    pub(crate) part: Option<ReviewPart>,
    /// The comment's text, which only the read that made the entry has.
    #[serde(skip)]
    pub(crate) body: Option<String>,
    /// What a new comment's update says in place of counting it, as the
    /// machine that read it decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notice: Option<String>,
}

impl From<String> for Entry {
    fn from(fingerprint: String) -> Self {
        Self {
            fingerprint,
            ..Self::default()
        }
    }
}

impl From<&str> for Entry {
    fn from(fingerprint: &str) -> Self {
        Self::from(fingerprint.to_owned())
    }
}

impl Entry {
    pub(crate) fn new(fingerprint: String, author: String) -> Self {
        Self {
            fingerprint,
            author,
            ..Self::default()
        }
    }

    pub(crate) fn of_review(self, part: Option<ReviewPart>) -> Self {
        Self { part, ..self }
    }

    pub(crate) fn with_body(self, body: Option<String>) -> Self {
        Self { body, ..self }
    }

    pub(crate) fn recorded(&self) -> bool {
        !self.fingerprint.is_empty()
    }
}

/// One entry per reviewer, so reviewers who share a name still change it
/// when one of them changes theirs.
pub(crate) fn verdict_entries(
    verdicts: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, Entry)> {
    let mut by_reviewer = BTreeMap::<String, Vec<String>>::new();
    for (reviewer, verdict) in verdicts {
        by_reviewer.entry(reviewer).or_default().push(verdict);
    }
    by_reviewer
        .into_iter()
        .map(|(reviewer, mut verdicts)| {
            verdicts.sort();
            let entry = Entry::new(verdicts.join(","), reviewer.clone());
            (format!("verdict:{reviewer}"), entry)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    New,
    Edited,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Comment,
    InlineComment,
    Review,
}

impl Kind {
    fn of(key: &str) -> Self {
        match key.split_once(':').map(|(source, _)| source) {
            Some("reviews") => Self::Review,
            Some("inline") => Self::InlineComment,
            _ => Self::Comment,
        }
    }

    fn noun(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Comment, 1) => "comment",
            (Self::Comment, _) => "comments",
            (Self::InlineComment, 1) => "inline comment",
            (Self::InlineComment, _) => "inline comments",
            (Self::Review, 1) => "review",
            (Self::Review, _) => "reviews",
        }
    }

    fn change(self, change: Change) -> &'static str {
        match (change, self) {
            (Change::New, _) => "new",
            (Change::Edited, Self::Review) => "updated",
            (Change::Edited, _) => "edited",
            (Change::Deleted, _) => "deleted",
        }
    }
}

pub(crate) fn summary(
    previous: &BTreeMap<String, Entry>,
    next: &BTreeMap<String, Entry>,
) -> Option<String> {
    let mut counts = BTreeMap::<(Change, Kind, &str), usize>::new();
    for (key, entry) in next.iter().filter(|(_, entry)| entry.recorded()) {
        let change = match recorded(previous, key) {
            None if entry.notice.is_some() => continue,
            None => Change::New,
            Some(seen) if seen.fingerprint != entry.fingerprint => Change::Edited,
            Some(_) => continue,
        };
        *counts
            .entry((change, Kind::of(key), &entry.author))
            .or_default() += 1;
    }
    for (key, entry) in previous.iter().filter(|(_, entry)| entry.recorded()) {
        if recorded(next, key).is_none() {
            *counts
                .entry((Change::Deleted, Kind::of(key), &entry.author))
                .or_default() += 1;
        }
    }
    (!counts.is_empty()).then(|| {
        counts
            .into_iter()
            .map(|((change, kind, author), count)| {
                let words = format!("{count} {} {}", kind.change(change), kind.noun(count));
                if author.is_empty() {
                    words
                } else {
                    format!("{words} from {author}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// What the new comments of `next` that carry a notice say, each in an update
/// of its own.
pub(crate) fn notices<'a>(
    previous: &BTreeMap<String, Entry>,
    next: &'a BTreeMap<String, Entry>,
) -> Vec<&'a str> {
    (next.iter())
        .filter(|(key, entry)| entry.recorded() && recorded(previous, key).is_none())
        .filter_map(|(_, entry)| entry.notice.as_deref())
        .collect()
}

pub(crate) fn recorded<'a>(entries: &'a BTreeMap<String, Entry>, key: &str) -> Option<&'a Entry> {
    entries.get(key).filter(|entry| entry.recorded())
}
