//! The lines of "Blocked by" sections that issues hold for themselves,
//! apart from any space, where no dependency can record a blocker. A line
//! stays until it is removed or someone deletes it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::{Key, State, Write};

use crate::follow_ups::{FollowUp, FollowUps};
use crate::progress::blocker_sections::{self, DeletedLines};

shoal_store::stored_record! {
    /// A blocker that a line of an issue's "Blocked by" section lists for
    /// the issue itself.
    pub(crate) IssueLineKind(IssueLine) kind issue_blocker_lines {
        fn key(line: &IssueLine) -> Key {
            key(&line.issue, &line.blocker)
        }
    }
    schema = crate::SCHEMA;
    writer = IssueLineWriter;
    samples = tests::lines();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueLine {
    pub issue: ItemRef,
    pub blocker: ItemRef,
    /// A section Shoal wrote showed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub listed: bool,
}

impl IssueLine {
    /// What its line names, by which a deleted line is found.
    pub fn target(&self) -> &str {
        self.blocker.url()
    }

    /// The blocker, when it is of the issue's repository, whose "Blocks"
    /// section lists the issue, since agents change no other repository's
    /// items.
    pub fn blocking(&self) -> Option<&ItemRef> {
        let repository = self.issue.repository();
        Some(&self.blocker).filter(|blocker| blocker.belongs_to(repository).is_ok())
    }

    /// The URLs of the items whose sections show the line.
    fn items(&self) -> Vec<String> {
        let blocking = self.blocking().map(|item| item.url().to_owned());
        [self.issue.url().to_owned()]
            .into_iter()
            .chain(blocking)
            .collect()
    }
}

fn key(issue: &ItemRef, blocker: &ItemRef) -> Key {
    Key::of(&[&issue.identity(), &blocker.identity()])
}

/// Every issue's lines.
pub fn all(state: &State) -> Vec<IssueLine> {
    state.all::<IssueLineKind>().cloned().collect()
}

/// List `blocker` in the "Blocked by" section of `issue`, queueing the
/// sections it changes; a line it lists already stays as it is.
pub fn add(db: &Write<'_>, issue: &ItemRef, blocker: &ItemRef) -> FollowUps {
    if db
        .state()
        .get::<IssueLineKind>(&key(issue, blocker))
        .is_some()
    {
        return FollowUps::default();
    }
    let line = IssueLine {
        issue: issue.clone(),
        blocker: blocker.clone(),
        listed: false,
    };
    let queued = write_sections(db, &line.items());
    db.put(&IssueLineWriter::new(), line);
    queued
}

/// Take the line of `blocker` out of the section of `issue`, queueing the
/// sections it changes. None where the issue had no such line.
pub fn remove(db: &Write<'_>, issue: &ItemRef, blocker: &ItemRef) -> Option<FollowUps> {
    let key = key(issue, blocker);
    let line = db.state().get::<IssueLineKind>(&key).cloned()?;
    let queued = write_sections(db, &line.items());
    db.remove(&IssueLineWriter::new(), &key);
    Some(queued)
}

/// Mark each line of the issue whose identity is `issue` that its section
/// now shows, as `shown` names their targets, as listed.
pub fn mark_listed(db: &Write<'_>, issue: &str, shown: &std::collections::BTreeSet<String>) {
    let listing: Vec<IssueLine> = (db.state().all::<IssueLineKind>())
        .filter(|line| !line.listed && line.issue.identity() == issue)
        .filter(|line| shown.contains(line.target()))
        .cloned()
        .collect();
    for line in listing {
        let listed = true;
        db.put(&IssueLineWriter::new(), IssueLine { listed, ..line });
    }
}

/// Forget each listed line that `deleted` names by its issue's identity
/// and its target, queueing the sections it leaves.
pub fn forget_deleted(db: &Write<'_>, deleted: &DeletedLines) -> FollowUps {
    let gone: Vec<IssueLine> = (db.state().all::<IssueLineKind>())
        .filter(|line| line.listed)
        .filter(|line| deleted.contains(&(line.issue.identity(), line.target().to_owned())))
        .cloned()
        .collect();
    (gone.iter())
        .filter_map(|line| remove(db, &line.issue, &line.blocker))
        .fold(FollowUps::default(), FollowUps::and)
}

/// Queue the sections of `items` and wake their writer.
fn write_sections(db: &Write<'_>, items: &[String]) -> FollowUps {
    blocker_sections::queue(db, items);
    FollowUps::call(FollowUp::WriteSections)
}

#[cfg(test)]
mod tests;
