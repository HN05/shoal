//! A repository's open issues and PRs, as the machine that reads them for
//! the hub last read them: [`docs/design/links.md`](../../../docs/design/links.md#open-items)
//! says which machine that is.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{forge::items::item::Item, time::UnixTime};

/// The open issues and PRs of one repository, by its origin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenItems {
    /// The open issues, then the open PRs, each newest first, as the last
    /// read that succeeded found them.
    pub items: Vec<Item>,
    /// When that read ran; none before the first read succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<UnixTime>,
    /// Why the latest read failed; none once a read succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl OpenItems {
    /// What a read at `at` that found `items` leaves.
    pub fn read(items: Vec<Item>, at: UnixTime) -> Self {
        Self {
            items,
            read_at: Some(at),
            error: None,
        }
    }

    /// These items, which a read that failed with `error` leaves as they
    /// were.
    pub fn failed(self, error: String) -> Self {
        Self {
            error: Some(error),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
