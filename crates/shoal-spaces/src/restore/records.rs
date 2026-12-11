//! Removal records: what `shoal restore` needs to reopen a space, kept
//! until the record expires.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::execution::recovery::{LastSession, SavedValue, StoppedAgent};
use crate::model::EventCause;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, Write};
use std::collections::HashSet;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};

use crate::{
    git,
    model::{
        Checkout, Checkpoint, CheckpointCause, KeptWorktree, RemovedSpace, Workspace, Worktree,
    },
    time::UnixTime,
};
use shoal_protocol::space_names::SpaceSelector;

fn kept_worktree(worktree: &Worktree, checkpoint: Checkpoint) -> Box<KeptWorktree> {
    Box::new(KeptWorktree {
        checkpoint,
        base: worktree.checkout.base().cloned(),
        head: worktree.head.clone(),
        builds_on: worktree.builds_on,
        setup_skipped: worktree.setup_skipped,
    })
}

mod row;

use row::{COLUMNS, Columns, removed_space};

/// True when no space has the record's ID.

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
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
        carried_on: Option<&ExecutionId>,
    ) -> Result<RemovedSpace> {
        let removed = (self.removal_record(daemon, id, checkpoint, cause, carried_on)).await?;
        let record = removed.clone();
        self.store
            .write(move |db| self::record(db, &record))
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
        (self.removal_record(daemon, id, checkpoint, cause, None)).await
    }

    /// [`Self::present_removal_record`], but for the agent `carried_on` ran
    /// as.
    async fn removal_record(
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
        let worktree = match (space.worktree(), checkpoint) {
            (Some(worktree), Some(checkpoint)) => Some(kept_worktree(worktree, checkpoint)),
            (Some(_), None) => anyhow::bail!("a worktree's record keeps a checkpoint"),
            (None, Some(_)) => anyhow::bail!("a space without a worktree has no checkpoint"),
            (None, None) => None,
        };
        let expires_at = match &worktree {
            Some(kept) => kept.checkpoint.expires_at,
            None => self.removed_files_expiry(daemon, &space).await,
        };
        // A parent on another machine stays, so a move or restore keeps it.
        let parent = match space.parent.clone() {
            Some(parent) => Some(parent),
            None => daemon.hub().parent_elsewhere(&space.id).await?,
        };
        let repository_id = space.repository_id().cloned();
        let priority = self.priority_set_on(&space.id);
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
            cause,
            removed_at: UnixTime::now(),
            expires_at,
            mode: space.mode,
            narrowing: space.narrowing,
            priority,
            root_dir: space.workdir.root_dir().map(Into::into),
            worktree,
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
    /// repository or a changed submodule, and a capped checkpoint's must be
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

    /// The branch must have commits of its own, so the files are left over
    /// from merged work rather than work never committed, and a checkpoint
    /// must keep them.
    pub async fn unsaved_files_are_leftovers(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<bool> {
        let Checkout::Created { base, .. } = &workspace.checkout else {
            return Ok(false);
        };
        Ok(
            git::status::commits_since(&workspace.path, base.commit.as_str()).await? > 0
                && (self.checkpoint_keeps_unsaved_files(
                    daemon,
                    workspace,
                    CheckpointCause::Removal,
                ))
                .await?,
        )
    }

    pub async fn removed_workspaces(&self) -> Result<Vec<RemovedSpace>> {
        let mut removed = self.removed_spaces().await?;
        removed.retain(|removed| removed.worktree.is_some());
        Ok(removed)
    }

    /// Newest first. Expired ones are gone even before the sweep deletes
    /// them.
    pub async fn removed_spaces(&self) -> Result<Vec<RemovedSpace>> {
        self.store
            .read(|db| {
                let present = present(db)?;
                let removed: Vec<RemovedSpace> = db
                    .prepare(&format!(
                        "SELECT {COLUMNS} FROM removed_spaces WHERE expires_at > unixepoch()
                            ORDER BY rowid DESC"
                    ))?
                    .query_map([], removed_space)?
                    .collect::<rusqlite::Result<_>>()?;
                Ok((removed.into_iter())
                    .filter(|removed| !present.contains(&removed.space_id))
                    .collect())
            })
            .await
    }

    /// Another joined machine keeps them now. Their checkpoints and kept
    /// session files go as those no record owns do.
    pub async fn forget_moved_records(&self, ids: Vec<SpaceId>) -> Result<()> {
        self.store
            .write(move |tx| {
                for id in &ids {
                    forget(tx, id)?;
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
            format!("no restorable space {selector}; a removed space has no number, so select it by its ID")
        })?;
        self.store
            .write(move |tx| claim(tx, &id))
            .await?
            .with_context(|| format!("no restorable space {selector}; shoal restore lists them"))
    }
}

/// Leaves out expired records.
pub fn kept_record_ids(db: &Read<'_>) -> Result<Vec<SpaceId>> {
    let present = present(db)?;
    let ids: Vec<SpaceId> = db
        .prepare(
            "SELECT space_id FROM removed_spaces WHERE expires_at > unixepoch()
                ORDER BY space_id",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids.into_iter().filter(|id| !present.contains(id)).collect())
}

/// The spaces this machine has, whose removal records no restore offers.
fn present(db: &Read<'_>) -> Result<HashSet<SpaceId>> {
    Ok(shoal_store::spaces::ids(db)?.into_iter().collect())
}

/// The conversion makes a chat that keeps the ID, so the record and its
/// checkpoints get one of their own, which a restore opens the workspace
/// under beside the chat. A disposable workspace has none. Runs in the
/// transaction that commits the conversion, so one that fails leaves them
/// the workspace's.
pub fn rekey_converted(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let recorded = tx
        .query_row(
            &format!("SELECT {COLUMNS} FROM removed_spaces WHERE space_id=?1"),
            [id],
            removed_space,
        )
        .optional()?;
    let Some(mut removed) = recorded.filter(|removed| removed.worktree.is_some()) else {
        return Ok(());
    };
    let own = SpaceId::generate();
    super::super::workspace::checkpoints::reassign(tx, id, &own)?;
    removed.space_id = own.clone();
    removed.kept_worktree_mut()?.checkpoint.workspace_id = own.clone();
    rewrite(tx, id, &removed)
}

/// Replaces one an earlier attempt left.
pub fn record(db: &Write<'_>, removed: &RemovedSpace) -> Result<()> {
    db.execute(
        &format!("INSERT OR REPLACE INTO removed_spaces({COLUMNS}) VALUES (?1,?2,?3,?4)"),
        Columns::of(removed).values().as_slice(),
    )?;
    Ok(())
}

/// Deletes the removal record of `id`, and with it, unless the space has
/// its record again, what it kept of the space: its threads, changes and
/// handoffs.
pub fn forget(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if delete(db, id)? && !crate::spaces::records::exists(&db.read(), id)? {
        forget_kept(db, id)?;
    }
    Ok(())
}

/// Deletes the removal record of `id`. Returns whether it had one.
fn delete(db: &Write<'_>, id: &SpaceId) -> Result<bool> {
    Ok(db.execute("DELETE FROM removed_spaces WHERE space_id=?1", [id])? == 1)
}

/// Deletes the removal records that expired, as [`forget`] does.
pub fn forget_expired(db: &Write<'_>) -> Result<()> {
    forget_selected(db, "expires_at <= unixepoch()", [])
}

/// Deletes the removal records of the repository `id`'s spaces, as
/// [`forget`] does, once the repository goes.
pub fn forget_repository(db: &Write<'_>, id: &RepositoryId) -> Result<()> {
    forget_selected(db, "repository_id=?1", [id])
}

/// Deletes the removal records that `filter` keeps, as [`forget`] does.
fn forget_selected(db: &Write<'_>, filter: &str, params: impl rusqlite::Params) -> Result<()> {
    for id in &selected(db, filter, params)? {
        forget(db, id)?;
    }
    Ok(())
}

/// The IDs of the removal records that `filter` keeps, expired or not.
fn selected(db: &Connection, filter: &str, params: impl rusqlite::Params) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "SELECT space_id FROM removed_spaces WHERE {filter}"
        ))?
        .query_map(params, |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Deletes what this machine keeps of the space `id` while either its
/// record or its removal record lasts, once neither does.
pub(crate) fn forget_kept(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    // Its threads go first: the edits and posts they take with them free
    // edits the space's posts kept.
    crate::threads::forget_space(db, id)?;
    crate::edits::records::forget_space(db, id)?;
    shoal_store::agent_handoffs::forget(db, id);
    Ok(())
}

/// Whether the space `id` has a removal record, expired or not.
pub(crate) fn kept(db: &Connection, id: &SpaceId) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM removed_spaces WHERE space_id=?1", [id])
}

/// Writes `removed` over the record of `id`, which keeps its place among
/// the newest.
fn rewrite(db: &Write<'_>, id: &SpaceId, removed: &RemovedSpace) -> Result<()> {
    let columns = Columns::of(removed);
    let mut values = columns.values().to_vec();
    values.push(id);
    db.execute(
        &format!("UPDATE removed_spaces SET ({COLUMNS})=(?1,?2,?3,?4) WHERE space_id=?5"),
        values.as_slice(),
    )?;
    Ok(())
}

/// As a root move that took its files there says, when it has a removal
/// record.
pub fn rehome_removed_chat(db: &Write<'_>, id: &SpaceId, root_dir: &std::path::Path) -> Result<()> {
    let Some(mut removed) = find(&db.read(), id)? else {
        return Ok(());
    };
    if removed.repository_id.is_none() {
        removed.root_dir = Some(root_dir.to_owned());
    }
    record(db, &removed)
}

/// How long a restore that started keeps its removal record, checkpoints and
/// attached files from expiring.
pub const RESTORE_CLAIM: std::time::Duration = std::time::Duration::from_secs(3600);

/// Keeps it, its checkpoints and its attached files for at least
/// [`RESTORE_CLAIM`].
fn claim(tx: &Write<'_>, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    let Some(mut removed) = find(&tx.read(), id)? else {
        return Ok(None);
    };
    let until = UnixTime::now() + RESTORE_CLAIM;
    super::super::workspace::checkpoints::keep_until(tx, &removed.space_id, until);
    crate::workspace_files::claim(tx, &removed.space_id, until)?;
    removed.expires_at = removed.expires_at.max(until);
    if let Ok(kept) = removed.kept_worktree_mut() {
        kept.checkpoint.expires_at = kept.checkpoint.expires_at.max(until);
    }
    rewrite(tx, &removed.space_id, &removed)?;
    Ok(Some(removed))
}

/// The record of `id`, whether or not it expired or a space has its ID.
pub fn stored(db: &Connection, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS} FROM removed_spaces WHERE space_id=?1"),
            [id],
            removed_space,
        )
        .optional()?)
}

fn find(db: &Read<'_>, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    if shoal_store::spaces::exists(db, id)? {
        return Ok(None);
    }
    Ok(db
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM removed_spaces WHERE space_id=?1
                    AND expires_at > unixepoch()"
            ),
            [id],
            removed_space,
        )
        .optional()?)
}

#[cfg(test)]
mod tests;
