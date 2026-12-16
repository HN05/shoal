//! A removal record: the part core keeps, which other subsystems read, and
//! the rest of the removed space, which this subsystem keeps.
use crate::forge::numbers::PullNumber;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{LastSession, StoppedAgent};
use shoal_protocol::model::{Base, Head, KeptLaunch, SpaceLinks, SpaceRef};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::transcripts::SessionFile;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::removed_spaces::{self, RemovedSpaceKind, RemovedSpaceRow, RemovedSpaceWriter};
use shoal_store::{Key, State, Write, kind_ids};
use std::path::PathBuf;

use crate::model::{Checkpoint, EventCause, KeptHeldWorktree, KeptWorktree, RemovedSpace};
use crate::time::UnixTime;
use crate::workspace::checkpoints::rows::StoredCheckpoint;

shoal_store::stored_record! {
    /// A removed space, as the column of its earlier row kept it.
    pub(super) RemovalRecord(StoredRemoval) in removed_spaces.record;
    samples = tests::samples();
}

shoal_store::stored_record! {
    /// What a removal record keeps of a removed space beside the record core
    /// keeps of it, with which it goes.
    pub(crate) RemovalKind(RemovalRow) kind removal_records {
        const REFERENCES: &'static [Reference<RemovalRow>] = &[Reference::kind::<RemovedSpaceKind>(
            "removed",
            |row| Some(Key::new(row.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<RemovalRow>] = &[BY_KEPT_WORKTREE];

        fn key(row: &RemovalRow) -> Key {
            Key::new(row.space_id.as_str())
        }

        fn space(row: &RemovalRow) -> Option<SpaceId> {
            Some(row.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = RemovalWriter;
    samples = tests::rows();
}

/// The removal record that keeps each worktree's removal checkpoint.
const BY_KEPT_WORKTREE: Index<RemovalRow> = Index {
    name: "by_kept_worktree",
    key: |row| {
        let kept = row.record.worktree.as_ref()?;
        Some(Key::new(kept.checkpoint.worktree_id().as_str()))
    },
};

/// Whether a removal record keeps the removal checkpoint of `worktree`, as
/// the worktree its space worked in, which the index finds, or as one it
/// held.
pub(crate) fn keeps_worktree(state: &State, worktree: &WorktreeId) -> bool {
    let key = Key::new(worktree.as_str());
    let worked_in = state.find::<RemovalKind>(&BY_KEPT_WORKTREE, &key).next();
    worked_in.is_some()
        || (state.all::<RemovalKind>()).any(|row| {
            (row.record.held_worktrees.iter())
                .any(|held| held.worktree.checkpoint.worktree_id() == worktree)
        })
}

/// A removal record's part that `shoal-spaces` keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct RemovalRow {
    space_id: SpaceId,
    #[serde(flatten)]
    record: StoredRemoval,
}

/// Puts the records that keep `removed` as the newest, over those of its
/// ID.
pub(super) fn put_newest(db: &Write<'_>, removed: &RemovedSpace) {
    let sequence = kind_ids::next(db, &RemovedSpaceWriter::new());
    put(db, removed, sequence);
}

/// Puts the records that keep `removed` in place of those of `id`, at the
/// place among the others that theirs had.
pub(super) fn replace(db: &Write<'_>, id: &SpaceId, removed: &RemovedSpace) {
    let replaced = removed_spaces::removed(&db.state(), id).map(|core| core.sequence);
    if *id != removed.space_id {
        db.remove(&RemovedSpaceWriter::new(), &Key::new(id.as_str()));
    }
    match replaced {
        Some(sequence) => put(db, removed, sequence),
        None => put_newest(db, removed),
    }
}

/// Puts the records that keep `removed` at `sequence`.
fn put(db: &Write<'_>, removed: &RemovedSpace, sequence: i64) {
    let (core, row) = split(removed.clone(), sequence);
    db.put(&RemovedSpaceWriter::new(), core);
    db.put(&RemovalWriter::new(), row);
}

pub(crate) fn kept_labels(
    state: &State,
    space: &SpaceId,
    worktree: &WorktreeId,
) -> shoal_protocol::labels::Labels {
    state
        .get::<RemovalKind>(&Key::new(space.as_str()))
        .and_then(|row| {
            row.record
                .worktree
                .as_deref()
                .into_iter()
                .chain(row.record.held_worktrees.iter().map(|held| &held.worktree))
                .find(|kept| kept.checkpoint.worktree_id() == worktree)
        })
        .map(|kept| kept.labels.clone())
        .unwrap_or_default()
}

/// The removal record of `id`, expired or not.
pub(super) fn read(state: &State, id: &SpaceId) -> Option<RemovedSpace> {
    let core = removed_spaces::removed(state, id)?;
    let row = state.get::<RemovalKind>(&Key::new(id.as_str()))?;
    Some(joined(core, row, removed_spaces::completed(state, id)))
}

/// Every removal record, expired or not, newest first.
pub(super) fn newest_first(state: &State) -> Vec<RemovedSpace> {
    let mut cores: Vec<_> = removed_spaces::all(state).collect();
    cores.sort_by_key(|core| std::cmp::Reverse(core.sequence));
    (cores.into_iter())
        .filter_map(|core| read(state, &core.space_id))
        .collect()
}

/// The record core keeps of `removed` at `sequence` and the one this
/// subsystem keeps.
fn split(removed: RemovedSpace, sequence: i64) -> (RemovedSpaceRow, RemovalRow) {
    let RemovedSpace {
        space_id,
        repository_id,
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        progress,
        cause,
        removed_at,
        expires_at,
        mode,
        narrowing,
        priority,
        root_dir,
        worktree,
        labels,
        disposable,
        agent_started,
        worked_in,
        completed: _,
        held_worktrees,
    } = removed;
    let record = StoredRemoval {
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        progress,
        cause,
        removed_at,
        mode,
        narrowing,
        priority,
        root_dir,
        worktree: worktree.map(|kept| Box::new(StoredWorktree::split(*kept))),
        labels,
        disposable,
        agent_started,
        worked_in,
        held_worktrees: (held_worktrees.into_iter())
            .map(StoredHeld::split)
            .collect(),
    };
    let core = RemovedSpaceRow {
        space_id: space_id.clone(),
        sequence,
        repository_id,
        expires_at,
    };
    (core, RemovalRow { space_id, record })
}

/// The removed space that `core` and `row` keep.
fn joined(core: &RemovedSpaceRow, row: &RemovalRow, completed: bool) -> RemovedSpace {
    let StoredRemoval {
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        progress,
        cause,
        removed_at,
        mode,
        narrowing,
        priority,
        root_dir,
        worktree,
        labels,
        disposable,
        agent_started,
        worked_in,
        held_worktrees,
    } = row.record.clone();
    RemovedSpace {
        completed,
        space_id: core.space_id.clone(),
        repository_id: core.repository_id.clone(),
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        progress,
        cause,
        removed_at,
        expires_at: core.expires_at,
        mode,
        narrowing,
        priority,
        root_dir,
        worktree: worktree.map(|stored| Box::new(stored.kept())),
        labels,
        disposable,
        agent_started,
        worked_in,
        held_worktrees: (held_worktrees.into_iter()).map(StoredHeld::kept).collect(),
    }
}

/// What a removal record holds: each field no column of its row holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredRemoval {
    #[serde(
        default,
        skip_serializing_if = "shoal_protocol::labels::Labels::is_empty"
    )]
    labels: shoal_protocol::labels::Labels,
    name: SpaceName,
    parent: SpaceRef,
    links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    agents: Vec<StoppedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last_sessions: Vec<LastSession>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    session_files: Vec<SessionFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<KeptLaunch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progress: Option<Box<shoal_protocol::progress::KeptProgress>>,
    cause: EventCause,
    removed_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    narrowing: PermissionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<Box<StoredWorktree>>,
    /// Only the record of a package of a disposable space, which goes on
    /// elsewhere, holds it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disposable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    agent_started: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worked_in: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held_worktrees: Vec<StoredHeld>,
}

/// What the record keeps of a worktree the space held without working
/// there, with the space's access to it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredHeld {
    #[serde(flatten)]
    worktree: StoredWorktree,
    access: shoal_protocol::model::Access,
}

impl StoredHeld {
    fn split(held: KeptHeldWorktree) -> Self {
        Self {
            worktree: StoredWorktree::split(held.worktree),
            access: held.access,
        }
    }

    fn kept(self) -> KeptHeldWorktree {
        KeptHeldWorktree {
            worktree: self.worktree.kept(),
            access: self.access,
        }
    }
}

/// What the record keeps of the space's worktree.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWorktree {
    #[serde(
        default,
        skip_serializing_if = "shoal_protocol::labels::Labels::is_empty"
    )]
    labels: shoal_protocol::labels::Labels,
    /// The checkpoint taken at removal.
    checkpoint: StoredCheckpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Base>,
    #[serde(flatten)]
    head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builds_on: Option<PullNumber>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    setup_skipped: bool,
}

impl StoredWorktree {
    /// The record of `kept`.
    fn split(kept: KeptWorktree) -> Self {
        let KeptWorktree {
            labels,
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        } = kept;
        let checkpoint = StoredCheckpoint::from(checkpoint);
        Self {
            labels,
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        }
    }

    /// What this record keeps of the worktree.
    fn kept(self) -> KeptWorktree {
        let Self {
            labels,
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        } = self;
        let checkpoint = Checkpoint::from(checkpoint);
        KeptWorktree {
            labels,
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        }
    }
}

#[cfg(test)]
mod tests;
