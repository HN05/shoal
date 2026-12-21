use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::{Key, State, Write};

use crate::follow_ups::{FollowUp, FollowUps};
use crate::progress::blocker_sections::{self, DeletedLines};

shoal_store::stored_record! {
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub listed: bool,
}

impl IssueLine {
    pub fn target(&self) -> &str {
        self.blocker.url()
    }

    /// Agents change no other repository's items, so only a blocker of the
    /// issue's repository gets a "Blocks" section.
    pub fn blocking(&self) -> Option<&ItemRef> {
        let repository = self.issue.repository();
        Some(&self.blocker).filter(|blocker| blocker.belongs_to(repository).is_ok())
    }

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

pub fn all(state: &State) -> Vec<IssueLine> {
    state.all::<IssueLineKind>().cloned().collect()
}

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

pub fn remove(db: &Write<'_>, issue: &ItemRef, blocker: &ItemRef) -> Option<FollowUps> {
    let key = key(issue, blocker);
    let line = db.state().get::<IssueLineKind>(&key).cloned()?;
    let queued = write_sections(db, &line.items());
    db.remove(&IssueLineWriter::new(), &key);
    Some(queued)
}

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

fn write_sections(db: &Write<'_>, items: &[String]) -> FollowUps {
    blocker_sections::queue(db, items);
    FollowUps::call(FollowUp::WriteSections)
}

#[cfg(test)]
mod tests;
