//! Finds the worktree a request names on any machine.
use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::{WorktreeRef, WorktreeSelector};

use super::records;
use crate::{Spaces, daemon::Daemon};

/// Where the home of a worktree is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whereabouts {
    Here(WorktreeRef),
    Elsewhere(Elsewhere),
}

/// A worktree whose home is another machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    pub worktree: WorktreeId,
    pub home: MemberId,
    /// The URL of its repository's origin, as its home reports it.
    pub origin: Option<String>,
    /// This machine's replica of it.
    pub replica: Option<WorktreeRef>,
}

impl Whereabouts {
    pub fn worktree(&self) -> &WorktreeId {
        match self {
            Self::Here(found) => &found.id,
            Self::Elsewhere(elsewhere) => &elsewhere.worktree,
        }
    }
}

impl Spaces {
    /// A worktree this machine has is found without the hub.
    pub async fn locate_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
    ) -> Result<Whereabouts> {
        let missing = match self.selected_worktree(selector) {
            Ok(found) => return Ok(self.whereabouts(found)),
            Err(missing) => missing,
        };
        let Some(listed) = daemon.hub().worktree_home(selector).await? else {
            return Err(missing);
        };
        let this = daemon.machines().this_machine().await?;
        if this.is_none_or(|this| this.id == listed.machine.id) {
            return Err(missing);
        }
        Ok(Whereabouts::Elsewhere(Elsewhere {
            worktree: listed.worktree,
            home: listed.machine.id,
            origin: listed.origin,
            replica: None,
        }))
    }

    fn whereabouts(&self, found: WorktreeRef) -> Whereabouts {
        match records::replica(&self.store.state(), &found.id) {
            None => Whereabouts::Here(found),
            Some(replica) => Whereabouts::Elsewhere(Elsewhere {
                worktree: found.id.clone(),
                home: replica.home,
                origin: None,
                replica: Some(found),
            }),
        }
    }
}
