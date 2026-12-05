//! Removal records: what `shoal restore` needs to reopen a space, kept
//! until the record expires.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::execution::recovery::{LastSession, SavedValue, StoppedAgent};
use crate::model::EventCause;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    git,
    model::{
        Checkout, Checkpoint, CheckpointCause, KeptChat, KeptWorkspace, RemovedKind, RemovedSpace,
        Space, Workspace, Worktree,
    },
    time::UnixTime,
};
use shoal_protocol::space_names::SpaceSelector;

fn kept_workspace(worktree: &Worktree, checkpoint: Checkpoint) -> RemovedKind {
    RemovedKind::Workspace(Box::new(KeptWorkspace {
        checkpoint,
        base: worktree.checkout.base().cloned(),
        head: worktree.head.clone(),
        builds_on: worktree.builds_on,
        setup_skipped: worktree.setup_skipped,
        pending_review: None,
    }))
}

/// How and where its agent ran.
fn kept_chat(space: &Space) -> RemovedKind {
    RemovedKind::Chat {
        chat: Box::new(KeptChat {
            mode: (space.mode.clone()).unwrap_or_else(crate::model::chat_mode),
            narrowing: space.narrowing,
            workspace: space.workdir.workspace().cloned(),
            root_dir: space.workdir.root_dir().map(Into::into),
        }),
    }
}

mod row;

use row::{COLUMNS, Columns, removed_space};

/// True when no space has the record's ID.
const GONE: &str = "space_id NOT IN (SELECT id FROM spaces)";

impl Spaces {
    /// Takes the checkpoint and records the space before any file is
    /// deleted, so an interrupted or failed removal stays restorable. Leaves
    /// out the agent `carried_on` ran as, which carries on in the chat the
    /// workspace becomes; that chat gives the record an ID of its own once
    /// it commits. Records of spaces that still exist are not listed.
    pub async fn save_removal_record(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: EventCause,
        carried_on: Option<&ExecutionId>,
    ) -> Result<RemovedSpace> {
        let checkpoint = self
            .checkpoint(daemon, workspace, CheckpointCause::Removal, None)
            .await?;
        // Removal refuses link changes, so links read now are final, unlike
        // those of the snapshot taken before it started. The spaces below go
        // first, so its parent is still there.
        let Workspace { links, parent, .. } = self.workspace_by_id(&workspace.id).await?;
        // A parent on another machine stays, so a restore keeps it.
        let parent = match parent {
            Some(parent) => Some(parent),
            None => daemon.hub().parent_elsewhere(&workspace.id).await?,
        };
        let (agents, last_sessions) = self.saved_agents(&workspace.id, carried_on).await?;
        // The agents carrying on in the chat keep the session files.
        let session_files = match carried_on {
            Some(_) => Vec::new(),
            None => (self.unplaced_sessions(daemon, &Space::from(workspace.clone()))).await,
        };
        let removed = RemovedSpace {
            space_id: workspace.id.clone(),
            repository_id: Some(workspace.repository_id().clone()),
            name: workspace.name.clone(),
            expires_at: checkpoint.expires_at,
            parent,
            links,
            agents,
            last_sessions,
            session_files,
            launch: None,
            cause,
            removed_at: UnixTime::now(),
            kind: kept_workspace(&workspace.repository.worktree, checkpoint),
        };
        let record = removed.clone();
        self.store
            .write(move |db| self::record(db, &record))
            .await?;
        Ok(removed)
    }

    /// Runs before its state is deleted. Keeps how and where its agent ran,
    /// with the stopped agent and last session it saved, for the retention
    /// its files have too.
    pub async fn save_chat_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        // As for a workspace, its links and parent are final now.
        let removed = self.present_removal_record(daemon, id, None, cause).await?;
        let record = removed.clone();
        self.store
            .write(move |db| self::record(db, &record))
            .await?;
        Ok(removed)
    }

    /// Records nothing. Holds the stopped agents and last sessions, and a
    /// workspace at `checkpoint`, which the caller took, until that expires,
    /// or how and where a chat's agent ran, for the retention its files
    /// have.
    pub async fn present_removal_record(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        checkpoint: Option<Checkpoint>,
        cause: EventCause,
    ) -> Result<RemovedSpace> {
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        let (agents, last_sessions) = self.saved_agents(&space.id, None).await?;
        let session_files = self.unplaced_sessions(daemon, &space).await;
        let (kind, expires_at) = match (space.worktree(), checkpoint) {
            (Some(worktree), Some(checkpoint)) => {
                let expires_at = checkpoint.expires_at;
                (kept_workspace(worktree, checkpoint), expires_at)
            }
            (Some(_), None) => anyhow::bail!("a workspace's record keeps a checkpoint"),
            (None, _) => {
                let expires_at = self.removed_files_expiry(daemon, &space).await;
                (kept_chat(&space), expires_at)
            }
        };
        // A parent on another machine stays, so a move or restore keeps it.
        let parent = match space.parent.clone() {
            Some(parent) => Some(parent),
            None => daemon.hub().parent_elsewhere(&space.id).await?,
        };
        let repository_id = space.repository_id().cloned();
        Ok(RemovedSpace {
            space_id: space.id,
            repository_id,
            name: space.name,
            parent,
            links: space.links,
            agents,
            last_sessions,
            session_files,
            launch: None,
            cause,
            removed_at: UnixTime::now(),
            expires_at,
            kind,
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
            None => match crate::removal::holds_starting_files(workspace).await? {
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
        removed.retain(|removed| removed.workspace().is_some());
        Ok(removed)
    }

    /// Newest first. Expired ones are gone even before the sweep deletes
    /// them.
    pub async fn removed_spaces(&self) -> Result<Vec<RemovedSpace>> {
        self.store
            .read(|db| {
                Ok(db
                    .prepare(&format!(
                        "SELECT {COLUMNS} FROM removed_spaces WHERE expires_at > unixepoch()
                            AND {GONE} ORDER BY rowid DESC"
                    ))?
                    .query_map([], removed_space)?
                    .collect::<rusqlite::Result<_>>()?)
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
pub fn kept_record_ids(db: &Connection) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare(&format!(
            "SELECT space_id FROM removed_spaces WHERE expires_at > unixepoch()
                AND {GONE} ORDER BY space_id"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The conversion makes a chat that keeps the ID, so the record and its
/// checkpoints get one of their own, which a restore opens the workspace
/// under beside the chat. A disposable workspace has none. Runs in the
/// transaction that commits the conversion, so one that fails leaves them
/// the workspace's.
pub fn rekey_converted(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let recorded = tx
        .query_row(
            &format!("SELECT {COLUMNS} FROM removed_spaces WHERE space_id=?1 AND NOT chat"),
            [id],
            removed_space,
        )
        .optional()?;
    let Some(mut removed) = recorded else {
        return Ok(());
    };
    let own = SpaceId::generate();
    super::super::workspace::checkpoints::reassign(tx, id, &own)?;
    removed.space_id = own.clone();
    removed.kept_workspace_mut()?.checkpoint.workspace_id = own.clone();
    rewrite(tx, id, &removed)?;
    // The chats the conversion removed from its worktree ran in the
    // workspace the record restores, which the ID no longer names.
    for chat in moved_with(removed_chats(tx)?, id, &own) {
        rewrite(tx, &chat.space_id, &chat)?;
    }
    Ok(())
}

/// The removal records of chats, expired or not.
fn removed_chats(db: &Connection) -> Result<Vec<RemovedSpace>> {
    Ok(db
        .prepare(&format!("SELECT {COLUMNS} FROM removed_spaces WHERE chat"))?
        .query_map([], removed_space)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Of the removed `chats`, those that ran in the workspace `from`, each
/// naming `to` in its place.
fn moved_with(chats: Vec<RemovedSpace>, from: &SpaceId, to: &SpaceId) -> Vec<RemovedSpace> {
    let mut moved = Vec::new();
    for mut chat in chats {
        let RemovedKind::Chat { chat: kept } = &mut chat.kind else {
            continue;
        };
        let Some(workspace) = kept.workspace.as_mut().filter(|ran_in| ran_in.id == *from) else {
            continue;
        };
        workspace.id = to.clone();
        moved.push(chat);
    }
    moved
}

/// Replaces one an earlier attempt left.
pub fn record(db: &Write<'_>, removed: &RemovedSpace) -> Result<()> {
    db.execute(
        &format!("INSERT OR REPLACE INTO removed_spaces({COLUMNS}) VALUES (?1,?2,?3,?4,?5)"),
        Columns::of(removed).values().as_slice(),
    )?;
    Ok(())
}

/// Deletes the removal record of `id`, and with it, unless the space has
/// its record again, what it kept of the space: its threads, changes and
/// handoffs.
pub fn forget(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if delete(db, id)? && !crate::spaces::records::exists(db, id)? {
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
    shoal_store::agent_handoffs::forget(db, id)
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
        &format!("UPDATE removed_spaces SET ({COLUMNS})=(?1,?2,?3,?4,?5) WHERE space_id=?6"),
        values.as_slice(),
    )?;
    Ok(())
}

/// As a root move that took its files there says, when it has a removal
/// record.
pub fn rehome_removed_chat(db: &Write<'_>, id: &SpaceId, root_dir: &std::path::Path) -> Result<()> {
    let Some(mut removed) = find(db, id)? else {
        return Ok(());
    };
    if let RemovedKind::Chat { chat } = &mut removed.kind {
        chat.root_dir = Some(root_dir.to_owned());
    }
    record(db, &removed)
}

/// How long a restore that started keeps its removal record, checkpoints and
/// attached files from expiring.
pub const RESTORE_CLAIM: std::time::Duration = std::time::Duration::from_secs(3600);

/// Keeps it, its checkpoints and its attached files for at least
/// [`RESTORE_CLAIM`].
fn claim(tx: &Write<'_>, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    let Some(mut removed) = find(tx, id)? else {
        return Ok(None);
    };
    let until = UnixTime::now() + RESTORE_CLAIM;
    tx.execute(
        "UPDATE checkpoints SET expires_at=?2 WHERE workspace_id=?1 AND expires_at < ?2",
        params![removed.space_id, until],
    )?;
    crate::workspace_files::claim(tx, &removed.space_id, until)?;
    removed.expires_at = removed.expires_at.max(until);
    if let Ok(kept) = removed.kept_workspace_mut() {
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

fn find(db: &Connection, id: &SpaceId) -> Result<Option<RemovedSpace>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM removed_spaces WHERE space_id=?1
                    AND expires_at > unixepoch() AND {GONE}"
            ),
            [id],
            removed_space,
        )
        .optional()?)
}

#[cfg(test)]
mod tests;
