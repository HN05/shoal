use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use super::super::records::{KeptAccess, KeptWorker, RemovedWorktree};

/// Who a removed worktree opens again for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) opener: Opener,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Opener {
    /// The worker, a chat whose agent never ran, works there again.
    Worker(KeptWorker),
    /// A space with access holds the worktree as it opens.
    Holder(KeptAccess),
}

impl Opener {
    pub(super) fn space(&self) -> &SpaceId {
        match self {
            Self::Worker(worker) => &worker.space_id,
            Self::Holder(access) => &access.space_id,
        }
    }
}

/// The worker works in the worktree again when it is a chat whose agent
/// never ran, as `agentless` says, since no session has to move there.
/// Otherwise `caller`'s space opens it when it held the worktree, else the
/// first space left that did. Refuses a worktree no space left held, which
/// nothing would keep.
pub(super) fn plan(
    state: &State,
    removed: &RemovedWorktree,
    caller: Option<&SpaceId>,
    agentless: bool,
) -> Result<Plan> {
    let returning = (removed.worker.as_ref())
        .filter(|worker| agentless && shoal_store::spaces::is_chat(state, &worker.space_id));
    if let Some(worker) = returning {
        return Ok(Plan {
            opener: Opener::Worker(worker.clone()),
        });
    }
    let holders: Vec<&KeptAccess> = (removed.accesses.iter())
        .filter(|access| access.hold && shoal_store::spaces::exists(state, &access.space_id))
        .collect();
    let opener = (holders.iter())
        .find(|access| Some(&access.space_id) == caller)
        .or(holders.first())
        .map(|access| (*access).clone())
        .with_context(|| {
            format!(
                "no space left held worktree w{} to keep it; restore a space that held it first",
                removed.number
            )
        })?;
    Ok(Plan {
        opener: Opener::Holder(opener),
    })
}

/// The spaces the restore of `removed` gives access back to, one of which
/// its caller must control.
pub(crate) fn spaces_left(state: &State, removed: &RemovedWorktree) -> Vec<SpaceId> {
    (removed.accesses.iter())
        .map(|access| access.space_id.clone())
        .filter(|id| shoal_store::spaces::exists(state, id))
        .collect()
}

#[cfg(test)]
mod tests;
