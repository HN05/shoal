//! The sections Shoal keeps in issue and PR bodies for the blockers no
//! dependency records: "Blocked by" in the body of the assigned issue a
//! blocker holds back, whose lines deleting lifts, and "Blocks" in the body
//! of a blocking issue or PR of that issue's repository, a notice of what
//! it holds back. `docs/design/progress.md` says why.
use shoal_selectors::Selector;
use std::collections::{BTreeSet, HashMap};

use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::progress::{Recording, SectionState};

use super::blockers::Stored;
use super::issue_blockers::lines::IssueLine;
use super::section::{Markers, escaped};
use crate::state::BlockerKind;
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

/// The lines of "Blocked by" sections someone deleted, each by its issue's
/// identity and its blocker's target.
pub type DeletedLines = BTreeSet<(String, String)>;

/// A blocker of the space `space` that a "Blocked by" section lists.
#[derive(Debug, Clone)]
pub struct Listed {
    pub space: SpaceId,
    pub stored: Stored,
}

impl Stored {
    /// The assigned issue whose section lists the blocker, with where
    /// Shoal's part in its line stands.
    pub(super) fn section(&self) -> Option<(&ItemRef, SectionState)> {
        match &self.blocker.recorded {
            Some(Recording::Section { issue, state }) => Some((issue, *state)),
            _ => None,
        }
    }

    /// How the blocker cleared when someone deleted its line from the
    /// section of its issue, as `deleted` names.
    pub(super) fn deleted_line(&self, deleted: &DeletedLines) -> Option<String> {
        let (issue, state) = self.section()?;
        let line = (issue.identity(), self.blocker.target.clone());
        (state == SectionState::Listed && deleted.contains(&line)).then(|| {
            format!(
                "lifted on the forge: its line in the body of {} was deleted",
                issue.selector()
            )
        })
    }

    /// The issue or PR the blocker names whose "Blocks" section lists the
    /// assigned issue `issue`: one of that issue's repository, since agents
    /// change no other repository's items.
    fn blocking(&self, issue: &ItemRef) -> Option<&ItemRef> {
        (self.item.as_ref()).filter(|item| item.belongs_to(issue.repository()).is_ok())
    }

    /// What the blocker's line in a section is made of, so a change of it
    /// changes what Shoal writes.
    fn section_facts(&self) -> Option<(String, &str, &str, &str)> {
        let (issue, _) = self.section()?;
        let blocker = &self.blocker;
        Some((
            issue.identity(),
            &blocker.target,
            &blocker.name,
            &blocker.reason,
        ))
    }
}

/// The URLs of the items whose sections the change from the blockers
/// `before` to `after` changes: the assigned issues whose "Blocked by"
/// sections list them, and the items they name, whose "Blocks" sections
/// may. A blocker that newly waits for its line, as one added again does,
/// changes them too, since only a write lists it, and so does a listed one
/// that goes, which may leave another of its line waiting.
pub(super) fn changed_items(before: &[Stored], after: &[Stored]) -> BTreeSet<String> {
    fn facts(blockers: &[Stored]) -> BTreeSet<(String, &str, &str, &str)> {
        blockers.iter().filter_map(Stored::section_facts).collect()
    }
    fn in_state(blockers: &[Stored], wanted: SectionState) -> BTreeSet<(String, &str, &str, &str)> {
        (blockers.iter())
            .filter(|stored| stored.section().is_some_and(|(_, state)| state == wanted))
            .filter_map(Stored::section_facts)
            .collect()
    }
    let (was, is) = (facts(before), facts(after));
    let mut changed: BTreeSet<_> = was.symmetric_difference(&is).cloned().collect();
    let (listing, listed) = (SectionState::Listing, SectionState::Listed);
    changed.extend(&in_state(after, listing) - &in_state(before, listing));
    changed.extend(&in_state(before, listed) - &in_state(after, listed));
    let mut items = BTreeSet::new();
    for stored in before.iter().chain(after) {
        let Some(facts) = stored.section_facts() else {
            continue;
        };
        if !changed.contains(&facts) {
            continue;
        }
        if let Some((issue, _)) = stored.section() {
            items.insert(issue.url().to_owned());
            items.extend(stored.blocking(issue).map(|item| item.url().to_owned()));
        }
    }
    items
}

/// A line of a "Blocked by" section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The target of the blockers it lists, by which a deleted line is
    /// found.
    pub target: String,
    pub text: String,
    /// Whether a section Shoal wrote showed it.
    pub listed: bool,
}

/// What the sections of one item show.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sections {
    pub blocked_by: Vec<Line>,
    /// The URLs of the assigned issues the item blocks.
    pub blocks: Vec<String>,
}

/// What the sections of the item whose identity is `item` show, as the
/// blockers of every space `listed` holds and the issues' own `lines` list
/// them. `numbers` gives each space blocker's space its number.
pub fn sections(
    item: &str,
    listed: &[Listed],
    lines: &[IssueLine],
    numbers: &HashMap<SpaceId, SpaceNumber>,
) -> Sections {
    let mut sections = Sections::default();
    for stored in listed.iter().map(|listed| &listed.stored) {
        let Some((issue, state)) = stored.section() else {
            continue;
        };
        if issue.identity() == item {
            let listed = state == SectionState::Listed;
            sections.list(&stored.blocker.target, || line(stored, numbers), listed);
        }
        if (stored.blocking(issue)).is_some_and(|named| named.identity() == item) {
            sections.blocks(issue);
        }
    }
    for issue_line in lines {
        if issue_line.issue.identity() == item {
            let text = || format!("- {}", issue_line.target());
            sections.list(issue_line.target(), text, issue_line.listed);
        }
        if (issue_line.blocking()).is_some_and(|named| named.identity() == item) {
            sections.blocks(&issue_line.issue);
        }
    }
    sections
}

impl Sections {
    /// List the line of `target`, as `text` writes it, unless a line lists
    /// it already; `listed` says whether a section Shoal wrote showed it.
    fn list(&mut self, target: &str, text: impl FnOnce() -> String, listed: bool) {
        match (self.blocked_by.iter_mut()).find(|line| line.target == target) {
            Some(line) => line.listed |= listed,
            None => self.blocked_by.push(Line {
                target: target.to_owned(),
                text: text(),
                listed,
            }),
        }
    }

    /// Name `issue` among the issues the item blocks.
    fn blocks(&mut self, issue: &ItemRef) {
        let url = issue.url().to_owned();
        if !self.blocks.contains(&url) {
            self.blocks.push(url);
        }
    }
}

/// The line that lists `stored`: the item it names by its URL, or the
/// space by its number and name, with a hidden mark of its ID that tells
/// its line apart.
fn line(stored: &Stored, numbers: &HashMap<SpaceId, SpaceNumber>) -> String {
    let blocker = &stored.blocker;
    let reason = escaped(&blocker.reason);
    match blocker.kind {
        BlockerKind::Space | BlockerKind::Launch => {
            let name = escaped(&blocker.name);
            let id = &blocker.target;
            let space = match numbers.get(&SpaceId::from(id.clone())) {
                Some(number) => format!("Space {number} ({name})", number = Selector::from(number)),
                None => format!("Space {name}"),
            };
            format!("- {space}: {reason} <!-- shoal:space {id} -->")
        }
        _ => format!("- {}: {reason}", blocker.target),
    }
}

/// The "Blocked by" section of `lines`; none without any.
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

/// The "Blocks" section of `issues`; none without any.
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

/// What Shoal writes to an item's body.
#[derive(Debug, PartialEq, Eq)]
pub struct Rewritten {
    pub body: String,
    /// The targets whose lines the "Blocked by" section shows.
    pub shown: BTreeSet<String>,
}

/// The body `current` with its sections showing `sections`. A line a
/// section showed that `current` lacks stays out: someone deleted it, and
/// the blocker check lifts its blockers.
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

/// The targets among `targets`, of blockers whose lines a section of
/// `body` showed, that it no longer shows.
pub fn deleted<'a>(body: &str, targets: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let contents = BLOCKED_BY.contents(body);
    (targets.into_iter())
        .filter(|target| !shows(contents, target))
        .map(str::to_owned)
        .collect()
}

/// `body` without the list items of its "Blocked by" section that name
/// `target`, whoever wrote them, keeping its other lines; none where no
/// item names it. A section left without list items goes.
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

/// The issues and PRs the "Blocked by" section of `body` lists, each once,
/// whoever wrote their lines.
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

/// The list items of the section `contents`, each from its marker.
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

/// Whether a list item of the section `contents` names `target`, as a word
/// of its own.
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
