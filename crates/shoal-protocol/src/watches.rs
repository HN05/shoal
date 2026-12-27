//! Saved watches: what a space, or the user, keeps following, and what
//! changed since it last heard.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::watch_ids::WatchId;
use shoal_selectors::{Path, Selector};

use crate::time::UnixTime;

shoal_states::states!(
    /// What a watch tells of.
    #[derive(PartialOrd, Ord)]
    WatchedChange: ValueEnum {
        /// A member the watch's paths reach now and did not before.
        Added => "added",
        Removed => "removed",
        /// A member's own changes and activity.
        Changed => "changed",
    }
);

/// The changes a watch tells of, at least one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "BTreeSet<WatchedChange>", into = "BTreeSet<WatchedChange>")]
#[schemars(with = "BTreeSet<WatchedChange>")]
pub struct WatchedChanges(BTreeSet<WatchedChange>);

impl WatchedChanges {
    pub fn tells(&self, change: WatchedChange) -> bool {
        self.0.contains(&change)
    }

    pub fn is_every(&self) -> bool {
        self.0.len() == WatchedChange::ALL.len()
    }
}

impl Default for WatchedChanges {
    fn default() -> Self {
        Self(WatchedChange::ALL.iter().copied().collect())
    }
}

impl TryFrom<BTreeSet<WatchedChange>> for WatchedChanges {
    type Error = &'static str;

    fn try_from(changes: BTreeSet<WatchedChange>) -> Result<Self, Self::Error> {
        match changes.is_empty() {
            true => Err("a watch tells of at least one of added, removed and changed"),
            false => Ok(Self(changes)),
        }
    }
}

impl From<WatchedChanges> for BTreeSet<WatchedChange> {
    fn from(changes: WatchedChanges) -> Self {
        changes.0
    }
}

impl std::fmt::Display for WatchedChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let words: Vec<_> = self.0.iter().map(|change| change.as_str()).collect();
        f.write_str(&words.join(", "))
    }
}

shoal_states::states!(WatchState {
    Active => "active",
    /// Its space is done, so it neither reads nor tells until the
    /// completion is undone.
    Suspended => "suspended",
});

/// A saved watch, as `shoal view watches` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SavedWatch {
    pub id: WatchId,
    /// The space that hears of the changes; none for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Selector>,
    pub path: Path,
    pub on: WatchedChanges,
    pub state: WatchState,
    /// How many entities its path reached when it last read them; none
    /// before its first read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<usize>,
    /// How many changes its space has yet to receive.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending: usize,
    /// What it could not read when it last tried.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    pub created_at: UnixTime,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[cfg(test)]
mod tests;
