use std::path::PathBuf;

use anyhow::{Result, bail};

use super::RemovalRecord;
use super::steps::RemovalState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    Checked {
        directory_id: Option<&'a str>,
        workspace_paths: &'a [PathBuf],
        unattended: bool,
    },
    SpacesRemoved,
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    pub record: Option<RemovalRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(RemovalState),
    Forget,
}

impl Decision {
    fn to(next: Next) -> Self {
        Self { next, record: None }
    }
}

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

/// Its point of no return is deleting files: until then, an unattended
/// removal whose check finds something left is withdrawn; from then on, a
/// retry finishes it.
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
