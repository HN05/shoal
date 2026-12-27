use anyhow::{Context as _, Result, ensure};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::removal::WorktreeRelease;
use shoal_store::workspace_records::WorkspaceRow;
use shoal_store::{State, Write};

use super::changes::{self, Names, Release};
use super::records;
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{Access, GivenAccess, ListedWorktree, WorktreeAccessor, WorktreeHold};
use crate::replicas::{WorktreeCopy, records::copy_of};
use crate::state::WorkspaceState;
use crate::validate;

impl Spaces {
    /// Gives `space` `access` to `worktree`, held as `hold` says, or changes
    /// the access it has.
    pub async fn set_worktree_access(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        worktree: &WorktreeId,
        access: Access,
        hold: Option<WorktreeHold>,
    ) -> Result<GivenAccess> {
        let reason = hold.as_ref().and_then(|hold| hold.reason.as_deref());
        validate::reason("hold", reason)?;
        let standing = changes::standing(&self.store.state(), space, worktree);
        if standing.access.is_none() && !being_made(&self.store.state(), worktree) {
            self.readable_by_id(daemon, worktree).await?;
        }
        let (space, worktree) = (space.clone(), worktree.clone());
        (self.store)
            .write(move |tx| {
                let state = tx.state();
                ensure_ready(&state, &worktree)?;
                let standing = changes::standing(&state, &space, &worktree);
                let (shown, label) = names(&state, &space, &worktree);
                let names = Names::of(&shown, &label);
                changes::changed_access(&standing, access, hold.as_ref(), &names)?;
                records::grant(tx, &space, &worktree, access, hold);
                let state = tx.state();
                let accessor = (accessors(&state, &worktree).into_iter())
                    .find(|accessor| accessor.id == space)
                    .context("the space went meanwhile")?;
                let worktree = (records::worktrees(&state, std::slice::from_ref(&worktree)).pop())
                    .context("the worktree went meanwhile")?;
                Ok(GivenAccess { worktree, accessor })
            })
            .await
    }

    /// Ends `space`'s access to `worktree` and its hold. Without another
    /// space that keeps it, the worktree goes for every space. A space that
    /// works there moves into its repository's checkout first.
    pub async fn release_worktree(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        worktree: &WorktreeId,
    ) -> Result<WorktreeRelease> {
        let (releasing, released) = (space.clone(), worktree.clone());
        let release = (self.store)
            .write(move |tx| release(tx, &releasing, &released))
            .await?;
        match release {
            Release::End => Ok(WorktreeRelease::Kept),
            Release::RemoveForAll => (self.remove_worktree_for_all(daemon, worktree, Some(space)))
                .await
                .map(WorktreeRelease::Removed),
            Release::MoveOut => self.move_out_of(daemon, space, worktree).await,
        }
    }

    pub fn listed_worktrees(&self) -> Vec<ListedWorktree> {
        let state = self.store.state();
        listed(&state, shoal_store::spaces::workspace_rows(&state))
    }

    /// The worktrees of `repositories` that only holds keep once the spaces
    /// `removed` are gone, each with the spaces that then hold it.
    pub fn left_to_holders(
        &self,
        repositories: &[&RepositoryId],
        removed: &[SpaceId],
    ) -> Vec<ListedWorktree> {
        let state = self.store.state();
        let rows = shoal_store::spaces::workspace_rows(&state)
            .filter(|row| repositories.contains(&&row.repository_id));
        (listed(&state, rows).into_iter())
            .filter_map(|listed| held_without(listed, removed))
            .collect()
    }
}

/// A replica takes accesses while its machine makes it, as the space that has
/// it made gets one before it exists.
fn being_made(state: &State, worktree: &WorktreeId) -> bool {
    copy_of(state, worktree) == WorktreeCopy::Replica
        && shoal_store::spaces::worktree_row(state, worktree)
            .is_some_and(|row| row.state == WorkspaceState::Preparing)
}

/// Ends the access unless the worktree goes for every space or the space
/// moves out first, which the caller then runs.
pub(crate) fn release(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId) -> Result<Release> {
    let state = tx.state();
    let standing = changes::standing(&state, space, worktree);
    let (shown, label) = names(&state, space, worktree);
    let release = changes::released(&standing, &Names::of(&shown, &label))?;
    if release == Release::End {
        records::end(tx, space, worktree);
    }
    Ok(release)
}

fn ensure_ready(state: &State, worktree: &WorktreeId) -> Result<()> {
    let row = shoal_store::spaces::worktree_row(state, worktree).context("the worktree went")?;
    ensure!(
        row.state == WorkspaceState::Ready || being_made(state, worktree),
        "{} is {}, and only a ready worktree takes a new access",
        records::label(state, worktree),
        row.state
    );
    Ok(())
}

fn names(state: &State, space: &SpaceId, worktree: &WorktreeId) -> (String, String) {
    let shown = shoal_store::spaces::shown(state, space).to_string();
    (format!("space {shown}"), records::label(state, worktree))
}

fn listed<'a>(state: &State, rows: impl Iterator<Item = &'a WorkspaceRow>) -> Vec<ListedWorktree> {
    let ids: Vec<WorktreeId> = rows.map(|row| row.id.clone()).collect();
    let mut listed: Vec<ListedWorktree> = (records::worktrees(state, &ids).into_iter())
        .map(|worktree| ListedWorktree {
            accessors: accessors(state, &worktree.id),
            worktree,
        })
        .collect();
    listed.sort_by_key(|listed| listed.worktree.number);
    listed
}

/// `listed` with only its holders, unless a space other than `removed` works
/// there or none holds it.
fn held_without(listed: ListedWorktree, removed: &[SpaceId]) -> Option<ListedWorktree> {
    let mut accessors = listed.accessors;
    accessors.retain(|accessor| !removed.contains(&accessor.id));
    if accessors.iter().any(|accessor| accessor.works_there) {
        return None;
    }
    accessors.retain(|accessor| accessor.hold.is_some());
    (!accessors.is_empty()).then_some(ListedWorktree {
        worktree: listed.worktree,
        accessors,
    })
}

fn accessors(state: &State, worktree: &WorktreeId) -> Vec<WorktreeAccessor> {
    let workers: Vec<&SpaceId> = (shoal_store::spaces::working_in(state, worktree))
        .map(|row| &row.id)
        .collect();
    let mut accessors: Vec<WorktreeAccessor> = (records::stored_of(state, worktree).into_iter())
        .filter_map(|access| {
            let space = shoal_store::spaces::space(state, &access.space_id)?;
            Some(WorktreeAccessor {
                works_there: workers.contains(&&access.space_id),
                number: space.number.unwrap_or_default(),
                name: space.record.name.clone(),
                id: access.space_id,
                access: access.access,
                hold: access.hold,
            })
        })
        .collect();
    accessors.sort_by_key(|accessor| accessor.number);
    accessors
}

#[cfg(test)]
mod tests;
