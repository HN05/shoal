use crate::Spaces;
use crate::daemon::Daemon;
use crate::execution::recovery::{LastSession, SavedValue, StoppedAgent};
use crate::model::{EventCause, LaunchBlocker};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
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

fn keeping_held(state: &State, mut removed: RemovedSpace) -> RemovedSpace {
    let held = (removed.held_worktrees.iter())
        .filter_map(|id| crate::worktree_removals::records::read(state, id))
        .map(|kept| kept.expires_at);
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

pub(crate) fn kept_worktree(
    state: &State,
    worktree: &Worktree,
    checkpoint: Checkpoint,
) -> Result<Box<KeptWorktree>> {
    let row = shoal_store::spaces::worktree_row(state, &worktree.id)
        .context("the worktree was removed meanwhile")?;
    Ok(Box::new(KeptWorktree {
        labels: row.record.labels.clone(),
        checkpoint,
        base: worktree.checkout.base().cloned(),
        head: worktree.head.clone(),
        builds_on: worktree.builds_on,
        setup_skipped: worktree.setup_skipped,
        number: None,
    }))
}

mod row;

pub(crate) use row::{RemovalKind, keeps_worktree, kept_labels};

impl Spaces {
    /// The caller took `checkpoint` before deleting any of the worktree's
    /// files, so an interrupted or failed removal stays restorable.
    pub async fn save_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (checkpoint, held): (Option<Checkpoint>, Vec<WorktreeId>),
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        let removed = (self.removal_record(daemon, id, checkpoint, cause)).await?;
        let removed = RemovedSpace {
            held_worktrees: held,
            ..removed
        };
        let removed = for_removal(keeping_held(&self.store.state(), removed));
        let record = removed.clone();
        let records = self.records.clone();
        self.store
            .write(move |db| {
                self::record(db, &record);
                let watches = records.saved_watches();
                watches.keep_watches(db, &record.space_id, UnixTime::now());
                Ok(())
            })
            .await?;
        Ok(removed)
    }

    pub async fn present_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        (self.removal_record(daemon, id, checkpoint, cause))
            .await
            .map(for_removal)
    }

    pub(crate) async fn removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        // Removal refuses link changes, so links read now are final, unlike
        // those of the snapshot taken before it started. The spaces below go
        // first, so its parent is still there.
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        let (agents, last_sessions) = self.saved_agents(&space.id).await?;
        let launch = daemon.queue().unstarted_launch(&space.id).await?;
        let session_files = self.unplaced_sessions(daemon, &space).await;
        // Without a checkpoint, the worktree stays for the spaces that hold
        // it, and the record names it.
        let (worktree, worked_in) = match (space.worktree(), checkpoint) {
            (Some(worktree), Some(checkpoint)) => (
                Some(kept_worktree(&self.store.state(), worktree, checkpoint)?),
                None,
            ),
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
        let start_base = crate::spaces::start_base::of(&self.store.state(), &space.id);
        let agent_settings = self.own_agent_settings(&space.id);
        let agent_started = self.agent_started(&space.id).await?;
        Ok(RemovedSpace {
            space_id: space.id,
            repository_id,
            labels: space.labels,
            name: space.name,
            parent,
            links: space.links,
            agents,
            last_sessions,
            session_files,
            launch,
            runs: Vec::new(),
            progress: None,
            cause,
            removed_at: UnixTime::now(),
            expires_at,
            mode: space.mode,
            narrowing: space.narrowing,
            priority,
            start_base,
            agent_settings,
            root_dir: space.workdir.root_dir().map(Into::into),
            worktree,
            preparing: None,
            disposable: space.disposable,
            agent_started,
            worked_in,
            completed: false,
            held_worktrees: Vec::new(),
        })
    }

    async fn saved_agents(&self, id: &SpaceId) -> Result<(Vec<StoppedAgent>, Vec<LastSession>)> {
        let saved = self.saved_entries(id).await?;
        let agents = crate::execution::recovery::stopped_agents(&saved);
        let last_sessions: Vec<LastSession> = (saved.into_iter())
            .filter_map(|entry| match entry.value {
                SavedValue::LastSession(last) => Some(*last),
                _ => None,
            })
            .collect();
        Ok((agents, last_sessions))
    }

    /// A copy's starting files always count, since its starting checkpoint
    /// already holds them.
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

    /// Expired ones are gone even before the sweep deletes them.
    pub async fn removed_spaces(&self) -> Result<Vec<RemovedSpace>> {
        Ok(restorable(&self.store.state(), UnixTime::now()))
    }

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

    /// Keeps the record with its checkpoints for at least [`RESTORE_CLAIM`] in
    /// the same transaction, so expiry cannot delete them while the restore
    /// runs.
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

fn restorable(state: &State, now: UnixTime) -> Vec<RemovedSpace> {
    let present = present(state);
    let mut removed = row::newest_first(state);
    removed.retain(|removed| {
        restore(removed.expires_at, present.contains(&removed.space_id), now)
            == RestoreStatus::Available
    });
    removed
}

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

fn present(state: &State) -> HashSet<SpaceId> {
    shoal_store::spaces::ids(state).into_iter().collect()
}

pub fn record(db: &Write<'_>, removed: &RemovedSpace) {
    if !shoal_store::spaces::exists(&db.state(), &removed.space_id) {
        set_completion(db, &removed.space_id, removed.completed);
    }
    row::put_newest(db, removed);
}

pub fn forget(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if !crate::removed_operations::settled(&db.state(), id) {
        set_completion(db, id, false);
    }
    if delete(db, id) && !crate::spaces::records::exists(&db.state(), id) {
        forget_kept(db, id)?;
    }
    Ok(())
}

pub(crate) fn take(db: &Write<'_>, id: &SpaceId) -> Option<RemovedSpace> {
    let taken = stored(&db.state(), id)?;
    set_completion(db, id, false);
    delete(db, id);
    Some(taken)
}

fn delete(db: &Write<'_>, id: &SpaceId) -> bool {
    db.remove(&RemovedSpaceWriter::new(), &Key::new(id.as_str()))
}

pub fn forget_expired(db: &Write<'_>) -> Result<()> {
    let now = UnixTime::now();
    let expired = (removed_spaces::all(&db.state()))
        .filter(|removed| removed.expires_at <= now)
        .map(|removed| removed.space_id.clone())
        .collect();
    forget_each(db, expired)
}

pub fn forget_repository(db: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let removed = (removed_spaces::of_repository(&db.state(), id).into_iter())
        .map(|removed| removed.space_id.clone())
        .collect();
    forget_each(db, removed)
}

fn forget_each(db: &Write<'_>, ids: Vec<SpaceId>) -> Result<()> {
    for id in &ids {
        forget(db, id)?;
    }
    Ok(())
}

pub(crate) fn forget_kept(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    // Its threads go first: the edits and posts they take with them free
    // edits the space's posts kept.
    crate::threads::forget_space(db, id)?;
    shoal_daemon_base::alerts::forget_space(db, id);
    crate::edits::records::forget_space(db, id)?;
    shoal_store::agent_handoffs::forget(db, id);
    Ok(())
}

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

    pub(crate) async fn keep_earlier_record(
        &self,
        id: &SpaceId,
        held: Vec<WorktreeId>,
    ) -> Result<Option<RemovedSpace>> {
        let id = id.clone();
        (self.store)
            .write(move |db| {
                let Some(mut earlier) = row::read(&db.state(), &id) else {
                    return Ok(None);
                };
                for worktree in held {
                    if !earlier.held_worktrees.contains(&worktree) {
                        earlier.held_worktrees.push(worktree);
                    }
                }
                let kept = keeping_held(&db.state(), earlier);
                row::replace(db, &id, &kept);
                Ok(Some(kept))
            })
            .await
    }
}

pub const RESTORE_CLAIM: std::time::Duration = std::time::Duration::from_secs(3600);

fn claim(tx: &Write<'_>, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    let Some(mut removed) = find(&tx.state(), id) else {
        return Ok(None);
    };
    let until = UnixTime::now() + RESTORE_CLAIM;
    if let Some(kept) = removed.worktree.as_deref_mut() {
        let worktree = &kept.checkpoint.worktree_id;
        super::super::workspace::checkpoints::keep_until(tx, worktree, until);
        kept.checkpoint.expires_at = kept.checkpoint.expires_at.max(until);
    }
    for worktree in &removed.held_worktrees {
        crate::worktree_removals::records::keep_until(tx, worktree, until);
    }
    crate::workspace_files::claim(tx, &removed.space_id, until)?;
    removed.expires_at = removed.expires_at.max(until);
    row::replace(tx, id, &removed);
    Ok(Some(removed))
}

pub fn stored(state: &State, id: &SpaceId) -> Option<RemovedSpace> {
    row::read(state, id)
}

fn find(state: &State, id: &SpaceId) -> Option<RemovedSpace> {
    let live = shoal_store::spaces::exists(state, id);
    row::read(state, id).filter(|record| {
        restore(record.expires_at, live, UnixTime::now()) == RestoreStatus::Available
    })
}

#[cfg(test)]
mod tests;
