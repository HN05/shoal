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
        /// Cleanup started it, rather than someone asking.
        unattended: bool,
    },
    /// Its spaces are gone, so its files go from now on.
    SpacesRemoved,
    /// An unattended removal's check found something of the repository
    /// left, such as work in its checkout.
    Withdrawn,
}

/// What a decision changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    /// The record, when the decision changed it.
    pub record: Option<RemovalRecord>,
}

/// Where the removal goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(RemovalState),
    /// It is withdrawn, its operation forgotten, and the repository takes
    /// new work again.
    Forget,
}

impl Decision {
    fn to(next: Next) -> Self {
        Self { next, record: None }
    }
}

/// The record a removal starts with, once `event` checked the repository.
pub fn first(event: &Event<'_>) -> Result<RemovalRecord> {
    match event {
        Event::Checked {
            directory_id,
            workspace_paths,
            unattended,
        } => Ok(RemovalRecord {
            directory_id: directory_id.map(str::to_owned),
            workspace_paths: workspace_paths.to_vec(),
            unattended: *unattended,
        }),
        Event::SpacesRemoved | Event::Withdrawn => {
            bail!("a repository's removal starts with its check")
        }
    }
}

/// How `event` changes the removal of `record` that stands at `state`. Its
/// point of no return is deleting files: until then, an unattended removal
/// whose check finds something left is withdrawn; from then on, a retry
/// finishes it.
pub fn decide(state: RemovalState, record: &RemovalRecord, event: &Event<'_>) -> Result<Decision> {
    use RemovalState::{DeletingFiles, RemovingSpaces};
    Ok(match (state, event) {
        // A retry checks again what is left and keeps what it finds.
        (RemovingSpaces, Event::Checked { .. }) => Decision {
            next: Next::Stay,
            record: Some(first(event)?),
        },
        (DeletingFiles, Event::Checked { .. }) => {
            bail!("the repository's spaces are gone and its files are being deleted")
        }
        (RemovingSpaces, Event::SpacesRemoved) => Decision::to(Next::Move(DeletingFiles)),
        (DeletingFiles, Event::SpacesRemoved) => Decision::to(Next::Stay),
        // Someone asked for it, so a cleanup's check leaves it be.
        (RemovingSpaces, Event::Withdrawn) if record.unattended => Decision::to(Next::Forget),
        (RemovingSpaces | DeletingFiles, Event::Withdrawn) => Decision::to(Next::Stay),
    })
}

#[cfg(test)]
mod tests;
