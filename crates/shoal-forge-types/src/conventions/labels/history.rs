use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;
use shoal_time::UnixTime;

use crate::items::action::same_label;

/// One label added to or removed from an item, as the item's history
/// records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelEvent {
    pub label: String,
    pub added: bool,
    pub login: String,
    pub at: UnixTime,
}

/// Who added a label the item still carries, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LabelAddition {
    pub login: String,
    pub at: UnixTime,
}

/// The addition of `name` that no removal followed, from `events` in the
/// order they happened.
pub fn latest_addition(
    events: &[LabelEvent],
    name: &str,
    fold_case: bool,
) -> Option<LabelAddition> {
    let latest = (events.iter().rev()).find(|event| same_label(&event.label, name, fold_case))?;
    latest.added.then(|| LabelAddition {
        login: latest.login.clone(),
        at: latest.at,
    })
}

/// A label event or a push to a PR's branch, in the order of the PR's
/// history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullEvent {
    Label(LabelEvent),
    /// A push that left the PR's branch at `head`, or at a head the forge
    /// did not name.
    Push {
        head: Option<CommitId>,
    },
}

/// The head of the PR when `name` was last added, from `events` in the order
/// they happened, while no removal followed. With no push in the history,
/// the head never moved from `current`. With pushes only after the addition,
/// or a push before it whose head the forge did not name, the history does
/// not say which head it covered.
pub fn labelled_head(
    events: &[PullEvent],
    name: &str,
    fold_case: bool,
    current: &CommitId,
) -> Option<CommitId> {
    let mut pushed: Option<Option<&CommitId>> = None;
    let mut covered = None;
    for event in events {
        match event {
            PullEvent::Push { head } => pushed = Some(head.as_ref()),
            PullEvent::Label(label) if same_label(&label.label, name, fold_case) => {
                covered = label.added.then_some(pushed);
            }
            PullEvent::Label(_) => {}
        }
    }
    match covered? {
        Some(head) => head.cloned(),
        None => pushed.is_none().then(|| current.clone()),
    }
}

#[cfg(test)]
mod tests;
