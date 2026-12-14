//! The journal's write path: it builds each space event from the
//! [`SpaceEvent`] it records and the space's record, and appends it to the
//! change log as a journal entry. `docs/design/daemon.md` describes the
//! journal.
use crate::Write;
use crate::log::{self, EntryClass, Sequence};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{
    EventDetails, EventKind, EventWorktree, ShoalEventDetails, SpaceEvent,
};
use shoal_protocol::model::{EventCause, WorkspaceRef};
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::records::Json;
use crate::workspace_records::WorkspaceRecord;
use shoal_refs::BranchName;

pub mod bound;
pub mod expiry;
mod family;
mod files;
mod functions;
mod pruning;
mod record;
pub mod retention;
mod sources;

pub use family::{created, leaving, relinked};
pub use files::record as file_event;
pub use functions::register;
pub(crate) use functions::register_quiet;
#[cfg(feature = "test-support")]
pub use pruning::forget_space;
pub use pruning::{BATCH, forget_shoal_before};
pub use record::{EventRecord, JournalRecord};

/// Record `event` for the space `id`, in the transaction that makes the
/// change it records. A space that is gone records nothing.
pub fn append(db: &Write<'_>, id: &SpaceId, event: SpaceEvent) -> Result<()> {
    append_caused(db, id, event, None, None)
}

/// [`append`] `event` with what caused it and the error it ended with.
pub fn append_caused(
    db: &Write<'_>,
    id: &SpaceId,
    event: SpaceEvent,
    cause: Option<EventCause>,
    error: Option<&str>,
) -> Result<()> {
    let space = Space::of(&db.state(), id, &event);
    record_of(db, id, space, (event, cause, error))
}

/// [`append_caused`] on the connection a trigger's function receives, which
/// writes inside the statement that fired it. The triggers that earlier
/// migrations make read the space's rows, as the version they ran at kept
/// them.
pub(crate) fn record_caused(
    db: &Connection,
    id: &SpaceId,
    event: SpaceEvent,
    cause: Option<EventCause>,
    error: Option<&str>,
) -> Result<()> {
    let space = Space::read(db, id, &event)?;
    record_of(db, id, space, (event, cause, error))
}

/// Record `event` for the space `id` as `state`, which a commit leaves,
/// holds it.
pub(crate) fn record_in(
    db: &Connection,
    state: &crate::State,
    id: &SpaceId,
    event: SpaceEvent,
) -> Result<()> {
    let space = Space::of(state, id, &event);
    record_of(db, id, space, (event, None, None))
}

/// Record `event`, with its cause and error, for the space `id`, which is
/// `space` as it stands; nothing for a space that is gone.
fn record_of(
    db: &Connection,
    id: &SpaceId,
    space: Option<Space>,
    (event, cause, error): (SpaceEvent, Option<EventCause>, Option<&str>),
) -> Result<()> {
    let Some(space) = space else {
        return Ok(());
    };
    if workspaces_only(&event) && space.worktree.is_none() {
        return Ok(());
    }
    store_space_event(db, &space.details(id, event, cause, error))?;
    Ok(())
}

/// Store `details`, an event built whole, as [`append_caused`] stores the
/// one it builds.
pub(crate) fn store_space_event(db: &Connection, details: &EventDetails) -> Result<Sequence> {
    store_space_event_at(db, details, UnixTime::now())
}

/// [`store_space_event`] as an event recorded `at`.
pub(crate) fn store_space_event_at(
    db: &Connection,
    details: &EventDetails,
    at: UnixTime,
) -> Result<Sequence> {
    let record = JournalRecord::Space(Box::new(details.clone()));
    insert(
        db,
        at,
        Some(&details.space_id),
        details.kind().as_str(),
        &record,
    )
}

/// The workspace the workspace `id` builds on, as an event names it.
pub fn base_of(state: &crate::State, id: &SpaceId) -> Option<WorkspaceRef> {
    let base = crate::spaces::base_workspace(state, id)?;
    let named = crate::spaces::space(state, &base)?;
    let workspace = crate::spaces::workspace_row(state, &base)?;
    Some(WorkspaceRef {
        id: base,
        name: named.record.name.clone(),
        branch: match &workspace.head {
            crate::workspace_records::StoredHead::Branch(branch) => Some(branch.clone()),
            crate::workspace_records::StoredHead::Commit { .. } => None,
        },
    })
}

/// The removal of the space `id`, which names the parent it has as it goes.
pub fn removal(db: &crate::Read<'_>, id: &SpaceId) -> Result<SpaceEvent> {
    Ok(SpaceEvent::Removed {
        parent: crate::parent_records::named_parent(db.state(), id),
    })
}

/// Give the journaled creation of the workspace `id` the ref it started
/// from, `base_ref`, which its setup records after the creation. The
/// creation's entry still keeps its row then, which takes the new body.
pub fn amend_created_base(db: &Connection, id: &SpaceId, base_ref: &str) -> Result<()> {
    let created = log::Query {
        space: Some(id.clone()),
        class: Some(EntryClass::Journal),
        kinds: Some(vec![EventKind::Created.as_str().to_owned()]),
        ..log::Query::newest(1)
    };
    let Some(entry) = log::entries(db, &created)?.pop() else {
        return Ok(());
    };
    let Some(JournalRecord::Space(mut details)) =
        entry.body.map(|body| body.decode()).transpose()?
    else {
        return Ok(());
    };
    if let SpaceEvent::Created {
        base_ref: recorded, ..
    } = &mut details.event
    {
        *recorded = Some(base_ref.to_owned());
    }
    let record = JournalRecord::Space(details);
    log::replace_row_body(db, entry.header.sequence, EntryClass::Journal, &record)
}

/// Whether only a workspace records `event`, which a chat leaves out.
fn workspaces_only(event: &SpaceEvent) -> bool {
    matches!(
        event,
        SpaceEvent::Ready
            | SpaceEvent::SetupFailed
            | SpaceEvent::BranchChanged
            | SpaceEvent::BaseChanged { .. }
            | SpaceEvent::ParentChanged { .. }
            | SpaceEvent::DemoStarted { .. }
            | SpaceEvent::DemoStopped { .. }
            | SpaceEvent::SimulatorAcquired { .. }
            | SpaceEvent::SimulatorReleased { .. }
    )
}

/// Record `details`, an event of Shoal itself, which belongs to no space.
pub fn append_shoal(db: &Write<'_>, details: &ShoalEventDetails) -> Result<()> {
    let record = JournalRecord::Shoal(details.clone());
    insert(db, UnixTime::now(), None, details.kind.as_str(), &record)?;
    Ok(())
}

/// Append `record`, an event of `kind` of the space `space`, or of Shoal
/// without one, to the log as a journal entry recorded `at`.
fn insert(
    db: &Connection,
    at: UnixTime,
    space: Option<&SpaceId>,
    kind: &str,
    record: &JournalRecord,
) -> Result<Sequence> {
    let entry = log::NewEntry {
        at,
        space,
        thread: None,
        change: log::Change::Journal {
            kind,
            value: record,
        },
    };
    log::append_on(db, &entry)
}

/// What an event records of its space.
struct Space {
    worktree: Option<EventWorktree>,
    repository_id: Option<RepositoryId>,
    name: SpaceName,
}

impl Space {
    /// The space `id` as its records hold it, as `event` records it: a
    /// branch change names the branch the workspace observed. None once it
    /// is gone.
    fn of(state: &crate::State, id: &SpaceId, event: &SpaceEvent) -> Option<Self> {
        let space = crate::spaces::space(state, id)?;
        let workspace = crate::spaces::workspace_row(state, id);
        let worktree = workspace.map(|workspace| EventWorktree {
            path: workspace.path.clone(),
            branch: match event {
                SpaceEvent::BranchChanged => workspace.record.observed_branch.clone(),
                _ => workspace.branch().cloned(),
            },
        });
        Some(Self {
            worktree,
            repository_id: space.repository_id.clone(),
            name: space.record.name.clone(),
        })
    }

    /// The space `id` as its rows hold it, which [`Self::of`] reads from
    /// its records.
    fn read(db: &Connection, id: &SpaceId, event: &SpaceEvent) -> Result<Option<Self>> {
        let row = db
            .query_row(
                "SELECT spaces.repository_id,spaces.record AS space_record,workspaces.path,
                    workspaces.branch,workspaces.record AS workspace_record
                FROM spaces LEFT JOIN workspaces USING(id) WHERE spaces.id=?1",
                [id],
                |row| {
                    let stored = row.get::<_, Option<Json<WorkspaceRecord>>>("workspace_record")?;
                    Ok((
                        row.get(0)?,
                        crate::space_records::name(row, "space_record")?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<BranchName>>(3)?,
                        stored.map(Json::into_inner),
                    ))
                },
            )
            .optional()?;
        let Some((repository_id, name, path, branch, stored)) = row else {
            return Ok(None);
        };
        // A branch change names the branch the workspace observed.
        let branch = match event {
            SpaceEvent::BranchChanged => stored.and_then(|stored| stored.observed_branch),
            _ => branch,
        };
        let worktree = path.map(|path| EventWorktree {
            path: path.into(),
            branch,
        });
        Ok(Some(Self {
            worktree,
            repository_id,
            name,
        }))
    }

    fn details(
        self,
        id: &SpaceId,
        event: SpaceEvent,
        cause: Option<EventCause>,
        error: Option<&str>,
    ) -> EventDetails {
        EventDetails {
            space_id: id.clone(),
            worktree: self.worktree,
            repository_id: self.repository_id,
            name: self.name,
            cause,
            error: error.map(str::to_owned),
            event,
        }
    }
}

#[cfg(test)]
mod tests;
