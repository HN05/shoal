//! Removal records: what `shoal restore` needs to reopen a space, kept
//! until the record expires.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::execution::recovery::{LastSession, SavedValue, StoppedAgent};
use crate::model::{EventCause, LaunchBlocker};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::target_checks::lifecycle::{RestoreStatus, restore};
use shoal_store::removed_spaces::{self, RemovedSpaceWriter};
use shoal_store::{Key, State, Write};
use std::collections::HashSet;

use anyhow::{Context, Result};

use crate::{
    git,
    model::{Checkpoint, CheckpointCause, KeptWorktree, RemovedSpace, Workspace, Worktree},
    time::UnixTime,
};
use shoal_protocol::space_names::SpaceSelector;

pub(crate) fn forget_moved(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    forget(tx, id)?;
    set_completion(tx, id, false);
    Ok(())
}

pub(crate) fn set_completion(tx: &Write<'_>, id: &SpaceId, completed: bool) {
    use shoal_store::removed_spaces::{CompletedRemoval, CompletedRemovalWriter};
    let writer = CompletedRemovalWriter::new();
    if completed {
        tx.put(
            &writer,
            CompletedRemoval {
                space_id: id.clone(),
            },
        );
    } else {
        tx.remove(&writer, &Key::new(id.as_str()));
    }
}

/// `removed`, kept at least as long as the checkpoints of the worktrees it
/// held, which it owns.
fn keeping_held(mut removed: RemovedSpace) -> RemovedSpace {
    let held = (removed.held_worktrees.iter()).map(|held| held.worktree.checkpoint.expires_at);
    removed.expires_at = held.fold(removed.expires_at, UnixTime::max);
    removed
}

// A removal record can leave the network. Only a hub package can
// rely on the destination following the same space IDs.
fn for_removal(mut removed: RemovedSpace) -> RemovedSpace {
    if let Some(launch) = &mut removed.launch
        && launch.failed.is_none()
        && launch
            .blockers
            .iter()
            .any(|wait| matches!(wait, LaunchBlocker::Space { .. }))
    {
        launch.failed = Some("the launch waited for a space on its original network".into());
    }
    removed
}

pub(crate) fn kept_worktree(worktree: &Worktree, checkpoint: Checkpoint) -> Box<KeptWorktree> {
    Box::new(KeptWorktree {
        checkpoint,
        base: worktree.checkout.base().cloned(),
        head: worktree.head.clone(),
        builds_on: worktree.builds_on,
        setup_skipped: worktree.setup_skipped,
    })
}

mod row;

pub(crate) use row::{RemovalKind, keeps_worktree};

/// The worktree `worktree` as the removal record of `id` keeps it among
/// those the space held, as an earlier attempt at its removal wrote it.
pub(crate) fn kept_held(
    state: &shoal_store::State,
    id: &SpaceId,
    worktree: &shoal_ids::worktree_ids::WorktreeId,
) -> Option<crate::model::KeptHeldWorktree> {
    let removed = row::read(state, id)?;
    (removed.held_worktrees.into_iter())
        .find(|held| held.worktree.checkpoint.worktree_id == *worktree)
}

impl Spaces {
    /// Records the space, with its worktree at `checkpoint`, which the
    /// caller took before deleting any of the worktree's files, so an
    /// interrupted or failed removal stays restorable. Leaves out the agent
    /// `carried_on` ran as, which carries on in the chat the workspace
    /// becomes; that chat gives the record an ID of its own once it
    /// commits. Records of spaces that still exist are not listed.
    pub async fn save_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (checkpoint, held): (Option<Checkpoint>, Vec<crate::model::KeptHeldWorktree>),
        cause: EventCause,
        carried_on: Option<&ExecutionId>,
    ) -> Result<RemovedSpace> {
        let removed = (self.removal_record(daemon, id, checkpoint, cause, carried_on)).await?;
        let mut held = held;
        for unopened in unopened_held(&self.store.state(), id) {
            let worktree = &unopened.worktree.checkpoint.worktree_id;
            if !(held.iter()).any(|kept| kept.worktree.checkpoint.worktree_id == *worktree) {
                held.push(unopened);
            }
        }
        let removed = for_removal(keeping_held(RemovedSpace {
            held_worktrees: held,
            ..removed
        }));
        let record = removed.clone();
        self.store
            .write(move |db| {
                self::record(db, &record);
                Ok(())
            })
            .await?;
        Ok(removed)
    }

    /// Records nothing. Holds how and where its agent ran, its stopped
    /// agents and last sessions, and the launch waiting to start its agent.
    /// Keeps its worktree at `checkpoint`, which the caller took, until that
    /// expires, and a space without one for the retention its files have.
    pub async fn present_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        (self.removal_record(daemon, id, checkpoint, cause, None))
            .await
            .map(for_removal)
    }

    /// [`Self::present_removal_record`], but for the agent `carried_on` ran
    /// as.
    pub(crate) async fn removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
        carried_on: Option<&ExecutionId>,
    ) -> Result<RemovedSpace> {
        // Removal refuses link changes, so links read now are final, unlike
        // those of the snapshot taken before it started. The spaces below go
        // first, so its parent is still there.
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        let (agents, last_sessions) = self.saved_agents(&space.id, carried_on).await?;
        let launch = daemon.queue().unstarted_launch(&space.id).await?;
        // The agents carrying on in the chat keep the session files.
        let session_files = match carried_on {
            Some(_) => Vec::new(),
            None => self.unplaced_sessions(daemon, &space).await,
        };
        // Without a checkpoint, the worktree stays for the spaces that hold
        // it, and the record names it.
        let (worktree, worked_in) = match (space.worktree(), checkpoint) {
            (Some(worktree), Some(checkpoint)) => (Some(kept_worktree(worktree, checkpoint)), None),
            (Some(worktree), None) => (None, Some(worktree.id.clone())),
            (None, Some(_)) => anyhow::bail!("a space without a worktree has no checkpoint"),
            (None, None) => (None, None),
        };
        let expires_at = match &worktree {
            Some(kept) => kept.checkpoint.expires_at,
            None => self.removed_files_expiry(daemon, &space).await,
        };
        // A parent on another machine stays, so a move or restore keeps it.
        let parent = match space.parent.clone() {
            Some(parent) => parent,
            None => daemon
                .hub()
                .parent_elsewhere(&space.id)
                .await?
                .context("the parent of the space being removed is unavailable")?,
        };
        let repository_id = space.repository_id().cloned();
        let priority = self.priority_set_on(&space.id);
        let agent_started = self.agent_started(&space.id).await?;
        Ok(RemovedSpace {
            space_id: space.id,
            repository_id,
            name: space.name,
            parent,
            links: space.links,
            agents,
            last_sessions,
            session_files,
            launch,
            progress: None,
            cause,
            removed_at: UnixTime::now(),
            expires_at,
            mode: space.mode,
            narrowing: space.narrowing,
            priority,
            root_dir: space.workdir.root_dir().map(Into::into),
            worktree,
            disposable: space.disposable,
            agent_started,
            worked_in,
            completed: false,
            held_worktrees: Vec::new(),
        })
    }

    /// The removal deletes them with its state. Leaves out the agent
    /// `carried_on` ran as, which carries on elsewhere.
    async fn saved_agents(
        &self,
        id: &SpaceId,
        carried_on: Option<&ExecutionId>,
    ) -> Result<(Vec<StoppedAgent>, Vec<LastSession>)> {
        let saved = self.saved_entries(id).await?;
        let mut agents = crate::execution::recovery::stopped_agents(&saved);
        agents.retain(|agent| Some(&agent.execution) != carried_on);
        let mut last_sessions: Vec<LastSession> = (saved.into_iter())
            .filter_map(|entry| match entry.value {
                SavedValue::LastSession(last) => Some(*last),
                _ => None,
            })
            .collect();
        last_sessions.retain(|last| Some(&last.execution) != carried_on);
        Ok((agents, last_sessions))
    }

    /// Includes what is left of a worktree Git disowned. None may be a nested
    /// repository, a changed submodule or an untracked file too large for a
    /// snapshot, and a capped checkpoint's must be
    /// within the archive limit. A copy's starting files always count, since
    /// its starting checkpoint already holds them.
    pub async fn checkpoint_keeps_unsaved_files(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
    ) -> Result<bool> {
        let bytes = match self.left_files(daemon, workspace).await? {
            Some(left) => left.unsaved_bytes().await?,
            None => match crate::inspection::holds_starting_files(workspace).await? {
                true => return Ok(true),
                false => git::checkpoint::unsaved_bytes(&workspace.path).await?,
            },
        };
        let Some(bytes) = bytes else {
            return Ok(false);
        };
        self.within_archive_limit(daemon, workspace, cause, bytes)
            .await
    }

    /// Whether a checkpoint of `cause` keeps `bytes` of unsaved files.
    pub(crate) async fn within_archive_limit(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        bytes: u64,
    ) -> Result<bool> {
        if !cause.capped() {
            return Ok(true);
        }
        let settings = daemon
            .settings()
            .workspace_settings(workspace)
            .await?
            .into_settings()
            .cleanup
            .restore;
        Ok(bytes <= settings.archive_max_bytes())
    }

    pub async fn removed_workspaces(&self) -> Result<Vec<RemovedSpace>> {
        let mut removed = self.removed_spaces().await?;
        removed.retain(|removed| removed.worktree.is_some());
        Ok(removed)
    }

    pub fn keeps_record(&self, selector: &SpaceSelector) -> bool {
        selector
            .given_id()
            .is_some_and(|id| find(&self.store.state(), id).is_some())
    }

    /// Newest first. Expired ones are gone even before the sweep deletes
    /// them.
    pub async fn removed_spaces(&self) -> Result<Vec<RemovedSpace>> {
        Ok(restorable(&self.store.state(), UnixTime::now()))
    }

    /// Another joined machine keeps them now. Their checkpoints and kept
    /// session files go as those no record owns do.
    pub async fn forget_moved_records(&self, ids: Vec<SpaceId>) -> Result<()> {
        self.store
            .write(move |tx| {
                for id in &ids {
                    forget_moved(tx, id)?;
                }
                Ok(())
            })
            .await
    }

    /// Keeps the record with its checkpoints for at least [`RESTORE_CLAIM`]
    /// in the same transaction, so expiry cannot delete them while the
    /// restore runs.
    pub async fn claim_removed_space(&self, selector: &SpaceSelector) -> Result<RemovedSpace> {
        let id = (selector.given_id().cloned()).with_context(|| {
            format!("cannot restore {selector} by number. Run shoal restore to find the removed space's ID")
        })?;
        self.store
            .write(move |tx| claim(tx, &id))
            .await?
            .with_context(|| {
                format!("cannot restore {selector}. Run shoal restore to list available spaces")
            })
    }
}

/// The removal records a restore offers at `now`, newest first: those
/// that have not expired, of spaces this machine does not have.
fn restorable(state: &State, now: UnixTime) -> Vec<RemovedSpace> {
    let present = present(state);
    let mut removed = row::newest_first(state);
    removed.retain(|removed| {
        restore(removed.expires_at, present.contains(&removed.space_id), now)
            == RestoreStatus::Available
    });
    removed
}

/// Leaves out expired records.
pub fn kept_record_ids(state: &State) -> Vec<SpaceId> {
    let present = present(state);
    let now = UnixTime::now();
    (removed_spaces::all(state))
        .filter(|removed| {
            restore(removed.expires_at, present.contains(&removed.space_id), now)
                == RestoreStatus::Available
        })
        .map(|removed| removed.space_id.clone())
        .collect()
}

/// The spaces this machine has, whose removal records no restore offers.
fn present(state: &State) -> HashSet<SpaceId> {
    shoal_store::spaces::ids(state).into_iter().collect()
}

/// The conversion makes a chat that keeps the ID, so the record gets one
/// of its own, which a restore opens the workspace under beside the chat.
/// Its checkpoints stay its worktree's. A disposable workspace has none.
/// Runs in the transaction that commits the conversion, so one that fails
/// leaves the record the workspace's.
pub fn rekey_converted(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let recorded = row::read(&tx.state(), id);
    let Some(mut removed) = recorded.filter(|removed| removed.had_worktree()) else {
        return Ok(());
    };
    removed.space_id = SpaceId::generate();
    row::replace(tx, id, &removed);
    Ok(())
}

/// The newest record, which replaces one an earlier attempt left.
pub fn record(db: &Write<'_>, removed: &RemovedSpace) {
    if !shoal_store::spaces::exists(&db.state(), &removed.space_id) {
        set_completion(db, &removed.space_id, removed.completed);
    }
    row::put_newest(db, removed);
}

/// Deletes the removal record of `id`, and with it, unless the space has
/// its record again, what it kept of the space: its threads, changes and
/// handoffs.
pub fn forget(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if !crate::removed_operations::settled(&db.state(), id) {
        set_completion(db, id, false);
    }
    if delete(db, id) && !crate::spaces::records::exists(&db.state(), id) {
        forget_kept(db, id)?;
    }
    Ok(())
}

/// Deletes the removal record of `id`, leaving what it kept of the space
/// to the space that takes it. Returns the record, expired or not.
/// Takes the removal record of `id` as its space opens again. One that
/// keeps held worktrees stays with only those until each opens again, so
/// their checkpoints keep an owner should one fail; the restore list
/// leaves out the record of a space that is here.
pub(crate) fn take(db: &Write<'_>, id: &SpaceId) -> Option<RemovedSpace> {
    let taken = stored(&db.state(), id)?;
    set_completion(db, id, false);
    match taken.held_worktrees.is_empty() {
        true => {
            delete(db, id);
        }
        false => row::replace(
            db,
            id,
            &RemovedSpace {
                worktree: None,
                worked_in: None,
                ..taken.clone()
            },
        ),
    }
    Some(taken)
}

/// Forgets the held worktree `worktree` of the record of `id`, which opened
/// again, and the record once it keeps none.
pub(crate) fn forget_held(
    db: &Write<'_>,
    id: &SpaceId,
    worktree: &shoal_ids::worktree_ids::WorktreeId,
) {
    let Some(mut kept) = stored(&db.state(), id) else {
        return;
    };
    kept.held_worktrees
        .retain(|held| held.worktree.checkpoint.worktree_id != *worktree);
    match kept.held_worktrees.is_empty() {
        true => {
            delete(db, id);
        }
        false => row::replace(db, id, &kept),
    }
}

/// The held worktrees the record of `id` still keeps from a restore that
/// could not open them, which a new record of its removal keeps too.
pub(crate) fn unopened_held(
    state: &shoal_store::State,
    id: &SpaceId,
) -> Vec<crate::model::KeptHeldWorktree> {
    (stored(state, id).into_iter())
        .filter(|kept| kept.worktree.is_none() && kept.worked_in.is_none())
        .flat_map(|kept| kept.held_worktrees)
        .collect()
}

/// Deletes the removal record of `id`, which takes the part this subsystem
/// keeps with it. Returns whether it had one.
fn delete(db: &Write<'_>, id: &SpaceId) -> bool {
    db.remove(&RemovedSpaceWriter::new(), &Key::new(id.as_str()))
}

/// Deletes the removal records that expired, as [`forget`] does.
pub fn forget_expired(db: &Write<'_>) -> Result<()> {
    let now = UnixTime::now();
    let expired = (removed_spaces::all(&db.state()))
        .filter(|removed| removed.expires_at <= now)
        .map(|removed| removed.space_id.clone())
        .collect();
    forget_each(db, expired)
}

/// Deletes the removal records of the repository `id`'s spaces, as
/// [`forget`] does, once the repository goes.
pub fn forget_repository(db: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let removed = (removed_spaces::of_repository(&db.state(), id).into_iter())
        .map(|removed| removed.space_id.clone())
        .collect();
    forget_each(db, removed)
}

/// Deletes the removal records of `ids`, as [`forget`] does.
fn forget_each(db: &Write<'_>, ids: Vec<SpaceId>) -> Result<()> {
    for id in &ids {
        forget(db, id)?;
    }
    Ok(())
}

/// Deletes what this machine keeps of the space `id` while either its
/// record or its removal record lasts, once neither does.
pub(crate) fn forget_kept(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    // Its threads go first: the edits and posts they take with them free
    // edits the space's posts kept.
    crate::threads::forget_space(db, id)?;
    shoal_daemon_base::alerts::forget_space(db, id);
    crate::edits::records::forget_space(db, id)?;
    shoal_store::agent_handoffs::forget(db, id);
    Ok(())
}

/// As a root move that took its files there says, when it has a removal
/// record.
pub fn rehome_removed_chat(db: &Write<'_>, id: &SpaceId, root_dir: &std::path::Path) {
    let Some(mut removed) = find(&db.state(), id) else {
        return;
    };
    if removed.repository_id.is_none() {
        removed.root_dir = Some(root_dir.to_owned());
    }
    row::replace(db, id, &removed);
}

impl Spaces {
    /// The removal record of `id`, which names no worktree the space
    /// worked in, since that worktree's directory is gone.
    pub(crate) async fn drop_worked_in(&self, id: &SpaceId) -> Result<RemovedSpace> {
        let id = id.clone();
        (self.store)
            .write(move |db| {
                let kept = row::read(&db.state(), &id).context("the removal record went")?;
                let kept = RemovedSpace {
                    worked_in: None,
                    ..kept
                };
                row::replace(db, &id, &kept);
                Ok(kept)
            })
            .await
    }

    /// The removal record an earlier attempt at the removal of `id` wrote,
    /// now keeping `held`; none when no attempt wrote one.
    pub(crate) async fn keep_earlier_record(
        &self,
        id: &SpaceId,
        held: Vec<crate::model::KeptHeldWorktree>,
    ) -> Result<Option<RemovedSpace>> {
        let id = id.clone();
        (self.store)
            .write(move |db| {
                let Some(earlier) = row::read(&db.state(), &id) else {
                    return Ok(None);
                };
                let mut held = held;
                for unopened in &earlier.held_worktrees {
                    let worktree = &unopened.worktree.checkpoint.worktree_id;
                    if !(held.iter()).any(|kept| kept.worktree.checkpoint.worktree_id == *worktree)
                    {
                        held.push(unopened.clone());
                    }
                }
                let kept = keeping_held(RemovedSpace {
                    held_worktrees: held,
                    ..earlier
                });
                row::replace(db, &id, &kept);
                Ok(Some(kept))
            })
            .await
    }
}

/// How long a restore that started keeps its removal record, checkpoints and
/// attached files from expiring.
pub const RESTORE_CLAIM: std::time::Duration = std::time::Duration::from_secs(3600);

/// Keeps it, its checkpoints and its attached files for at least
/// [`RESTORE_CLAIM`].
fn claim(tx: &Write<'_>, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    let Some(mut removed) = find(&tx.state(), id) else {
        return Ok(None);
    };
    let until = UnixTime::now() + RESTORE_CLAIM;
    let held = removed
        .held_worktrees
        .iter_mut()
        .map(|held| &mut held.worktree);
    for kept in removed.worktree.as_deref_mut().into_iter().chain(held) {
        let worktree = &kept.checkpoint.worktree_id;
        super::super::workspace::checkpoints::keep_until(tx, worktree, until);
        kept.checkpoint.expires_at = kept.checkpoint.expires_at.max(until);
    }
    crate::workspace_files::claim(tx, &removed.space_id, until)?;
    removed.expires_at = removed.expires_at.max(until);
    row::replace(tx, id, &removed);
    Ok(Some(removed))
}

/// The record of `id`, whether or not it expired or a space has its ID.
pub fn stored(state: &State, id: &SpaceId) -> Option<RemovedSpace> {
    row::read(state, id)
}

/// The record of `id` a restore can open: one that has not expired, of a
/// space this machine does not have.
fn find(state: &State, id: &SpaceId) -> Option<RemovedSpace> {
    let live = shoal_store::spaces::exists(state, id);
    row::read(state, id).filter(|record| {
        restore(record.expires_at, live, UnixTime::now()) == RestoreStatus::Available
    })
}

#[cfg(test)]
mod tests;
