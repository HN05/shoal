//! The decisions of a repository's removal: pure functions of where it
//! stands, its record and an event, which return its next state and its
//! record's change. The removal ends with the repository's registration,
//! which takes its operation along.
use std::path::PathBuf;

use anyhow::{Result, bail};

use super::RemovalRecord;
use super::steps::RemovalState;

/// What happens to a removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The removal verified the repository's workspaces and is about to
    /// remove its spaces, the checkout having `directory_id`.
    Checked {
        directory_id: Option<&'a str>,
        workspace_paths: &'a [PathBuf],
    },
    /// Its spaces are gone, so its files go from now on.
    SpacesRemoved,
}

/// What a decision changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub next: Option<RemovalState>,
    /// The record, when the decision changed it.
    pub record: Option<RemovalRecord>,
}

/// The record a removal starts with, once `event` checked the repository.
pub fn first(event: &Event<'_>) -> Result<RemovalRecord> {
    match event {
        Event::Checked {
            directory_id,
            workspace_paths,
        } => Ok(record(*directory_id, workspace_paths)),
        Event::SpacesRemoved => bail!("a repository's removal starts with its check"),
    }
}

/// How `event` changes the removal that stands at `state`. Its point of no
/// return is its first removed space: from then on, a retry finishes it.
pub fn decide(state: RemovalState, event: &Event<'_>) -> Result<Decision> {
    use RemovalState::{DeletingFiles, RemovingSpaces};
    Ok(match (state, event) {
        // A retry checks again what is left and keeps what it finds.
        (RemovingSpaces, Event::Checked { .. }) => Decision {
            next: None,
            record: Some(first(event)?),
        },
        (DeletingFiles, Event::Checked { .. }) => {
            bail!("the repository's spaces are gone and its files are being deleted")
        }
        (RemovingSpaces, Event::SpacesRemoved) => Decision {
            next: Some(DeletingFiles),
            record: None,
        },
        (DeletingFiles, Event::SpacesRemoved) => Decision {
            next: None,
            record: None,
        },
    })
}

fn record(directory_id: Option<&str>, workspace_paths: &[PathBuf]) -> RemovalRecord {
    RemovalRecord {
        directory_id: directory_id.map(str::to_owned),
        workspace_paths: workspace_paths.to_vec(),
    }
}

#[cfg(test)]
mod tests;
