use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::State;

use super::records;
use crate::model::{Access, WorktreeHold};
use crate::replicas::WorktreeCopy;

/// A space's standing in a worktree, which decides what a change of its
/// access does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Standing {
    pub(crate) access: Option<Access>,
    pub(crate) holds: bool,
    pub(crate) works_there: bool,
    /// Another space keeps it, so it stays without this one: one that works
    /// there or holds it, or for a replica any space with access.
    pub(crate) kept_by_others: bool,
    pub(crate) copy: WorktreeCopy,
}

/// What a release of a space's access does to the worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Release {
    End,
    /// The space keeps the worktree alone, which goes for every space.
    RemoveForAll,
    /// The space works there, so it moves into its repository's checkout
    /// before it lets the worktree go.
    MoveOut,
}

/// How people name the space and the worktree in a refusal.
pub(crate) struct Names<'a> {
    pub(crate) space: &'a str,
    pub(crate) worktree: &'a str,
}

impl<'a> Names<'a> {
    pub(crate) fn of(space: &'a str, worktree: &'a str) -> Self {
        Self { space, worktree }
    }
}

pub(crate) fn standing(state: &State, space: &SpaceId, worktree: &WorktreeId) -> Standing {
    let accesses = records::stored_of(state, worktree);
    let own = (accesses.iter()).find(|access| access.space_id == *space);
    let workers: Vec<&SpaceId> = (shoal_store::spaces::working_in(state, worktree))
        .map(|row| &row.id)
        .collect();
    let copy = crate::replicas::records::copy_of(state, worktree);
    let other_worker = workers.iter().any(|worker| *worker != space);
    let other_keeper = (records::accessors(state, worktree).iter())
        .any(|access| access.space != *space && copy.kept_by(access));
    Standing {
        access: own.map(|own| own.access),
        holds: own.is_some_and(|own| own.hold.is_some()),
        works_there: workers.contains(&space),
        kept_by_others: other_worker || other_keeper,
        copy,
    }
}

/// Refuses a change that would leave the worktree with no space keeping it,
/// or take the hold or the write access of the space working there.
pub(crate) fn changed_access(
    standing: &Standing,
    access: Access,
    hold: Option<&WorktreeHold>,
    names: &Names<'_>,
) -> Result<()> {
    let Names { space, worktree } = names;
    if standing.works_there {
        ensure!(
            hold.is_some(),
            "{space} works in {worktree}, so it keeps its hold on it"
        );
        ensure!(
            access == Access::Write || standing.access != Some(Access::Write),
            "{space} works in {worktree}, so it keeps write access to it"
        );
        return Ok(());
    }
    if hold.is_some() || !standing.holds || standing.copy == WorktreeCopy::Replica {
        return Ok(());
    }
    if !standing.kept_by_others {
        bail!(
            "{space} is the last space that holds {worktree}, which goes without a hold; run `shoal worktree release` to let it go, or keep the hold"
        );
    }
    Ok(())
}

pub(crate) fn released(standing: &Standing, names: &Names<'_>) -> Result<Release> {
    let Names { space, worktree } = names;
    if standing.access.is_none() {
        bail!("{space} has no access to {worktree}");
    }
    if standing.works_there {
        return Ok(Release::MoveOut);
    }
    let keeps = standing.holds || standing.copy == WorktreeCopy::Replica;
    Ok(match keeps && !standing.kept_by_others {
        true => Release::RemoveForAll,
        false => Release::End,
    })
}

#[cfg(test)]
mod tests;
