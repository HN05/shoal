use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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

#[cfg(test)]
mod tests;
