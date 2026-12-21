//! `docs/design/progress.md` says why Shoal keeps these sections for the issue
//! blockers no dependency records.
use std::collections::BTreeSet;

use super::issue_blockers::lines::IssueLine;
use super::section::Markers;
use shoal_forge_types::items::reference::ItemRef;

mod forge;
pub(crate) mod queue;
mod writer;

pub use queue::queue;
pub use writer::run;

pub const BLOCKED_BY: Markers = Markers {
    start: "<!-- shoal:blocked-by -->",
    end: "<!-- /shoal:blocked-by -->",
};

pub const BLOCKS: Markers = Markers {
    start: "<!-- shoal:blocks -->",
    end: "<!-- /shoal:blocks -->",
};

pub type DeletedLines = BTreeSet<(String, String)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub target: String,
    pub text: String,
    pub listed: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sections {
    pub blocked_by: Vec<Line>,
    pub blocks: Vec<String>,
}

pub fn sections(item: &str, lines: &[IssueLine]) -> Sections {
    let mut sections = Sections::default();
    for issue_line in lines {
        if issue_line.issue.identity() == item {
            sections.list(issue_line.target(), issue_line.listed);
        }
        if (issue_line.blocking()).is_some_and(|named| named.identity() == item) {
            sections.blocks(&issue_line.issue);
        }
    }
    sections
}

impl Sections {
    fn list(&mut self, target: &str, listed: bool) {
        match (self.blocked_by.iter_mut()).find(|line| line.target == target) {
            Some(line) => line.listed |= listed,
            None => self.blocked_by.push(Line {
                target: target.to_owned(),
                text: format!("- {target}"),
                listed,
            }),
        }
    }

    fn blocks(&mut self, issue: &ItemRef) {
        let url = issue.url().to_owned();
        if !self.blocks.contains(&url) {
            self.blocks.push(url);
        }
    }
}

fn blocked_by(lines: &[&Line]) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let mut text = vec![
        BLOCKED_BY.start.to_owned(),
        "**Blocked by**, as Shoal records it. Deleting a line lifts its blocker.".to_owned(),
        String::new(),
    ];
    text.extend(lines.iter().map(|line| line.text.clone()));
    text.push(BLOCKED_BY.end.to_owned());
    Some(text.join("\n"))
}

fn blocks(issues: &[String]) -> Option<String> {
    if issues.is_empty() {
        return None;
    }
    let mut text = vec![
        BLOCKS.start.to_owned(),
        "**Blocks** the work on these issues, as Shoal records it:".to_owned(),
        String::new(),
    ];
    text.extend(issues.iter().map(|issue| format!("- {issue}")));
    text.push(BLOCKS.end.to_owned());
    Some(text.join("\n"))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Rewritten {
    pub body: String,
    pub shown: BTreeSet<String>,
}

/// A line a section showed that `current` lacks stays out: someone deleted it,
/// and the blocker check lifts its blockers.
pub fn rewritten(current: &str, sections: &Sections) -> Rewritten {
    let contents = BLOCKED_BY.contents(current);
    let kept: Vec<&Line> = (sections.blocked_by.iter())
        .filter(|line| !line.listed || shows(contents, &line.target))
        .collect();
    let body = BLOCKED_BY.with_section(current, blocked_by(&kept).as_deref());
    let body = BLOCKS.with_section(&body, blocks(&sections.blocks).as_deref());
    Rewritten {
        body,
        shown: kept.into_iter().map(|line| line.target.clone()).collect(),
    }
}

pub fn deleted<'a>(body: &str, targets: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let contents = BLOCKED_BY.contents(body);
    (targets.into_iter())
        .filter(|target| !shows(contents, target))
        .map(str::to_owned)
        .collect()
}

pub fn without_line(body: &str, target: &str) -> Option<String> {
    let contents = BLOCKED_BY.contents(body)?;
    if !shows(Some(contents), target) {
        return None;
    }
    let kept: Vec<&str> = (contents.split('\n'))
        .filter(|line| !(is_list_item(line) && names(line.trim_start(), target)))
        .collect();
    let kept = kept.join("\n");
    let section = (list_items(Some(&kept)).next().is_some())
        .then(|| format!("{}{kept}{}", BLOCKED_BY.start, BLOCKED_BY.end));
    Some(BLOCKED_BY.with_section(body, section.as_deref()))
}

pub fn listed_items(body: &str) -> Vec<ItemRef> {
    let mut items: Vec<ItemRef> = Vec::new();
    for line in list_items(BLOCKED_BY.contents(body)) {
        let named = line[2..].split_whitespace().next().unwrap_or_default();
        let Ok(item) = named.trim_end_matches(':').parse::<ItemRef>() else {
            continue;
        };
        let new = !(items.iter()).any(|listed| listed.identity() == item.identity());
        if item.kind().item().is_some() && new {
            items.push(item);
        }
    }
    items
}

fn list_items(contents: Option<&str>) -> impl Iterator<Item = &str> {
    (contents.into_iter())
        .flat_map(str::lines)
        .filter(|line| is_list_item(line))
        .map(str::trim_start)
}

fn is_list_item(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("- ") || line.starts_with("* ")
}

fn shows(contents: Option<&str>, target: &str) -> bool {
    list_items(contents).any(|line| names(line, target))
}

fn names(line: &str, target: &str) -> bool {
    line.match_indices(target).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + target.len()..].chars().next();
        before.is_none_or(char::is_whitespace)
            && after.is_none_or(|after| after.is_whitespace() || after == ':')
    })
}

#[cfg(test)]
mod tests;
