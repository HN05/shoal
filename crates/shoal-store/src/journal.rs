//! The journal's write path: it builds each space event from the
//! [`SpaceEvent`] it records and the space's record, and stores it.
//! `docs/design/daemon.md` describes the journal.
use crate::Write;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{
    EventDetails, EventKind, EventWorktree, FileEventDetails, ShoalEventDetails, SpaceEvent,
};
use shoal_protocol::model::{EventCause, WorkspaceRef};
use shoal_protocol::space_names::SpaceName;

use crate::records::Json;
use crate::workspace_records::WorkspaceRecord;
use shoal_refs::BranchName;

mod files;
mod functions;
mod pruning;
mod record;
mod sources;

pub use functions::register;
pub(crate) use functions::register_quiet;
pub use pruning::{forget_shoal_before, forget_spaces};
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
    record_caused(db, id, event, cause, error)
}

/// [`append_caused`] on the connection a trigger's function receives, which
/// writes inside the statement that fired it.
pub(crate) fn record_caused(
    db: &Connection,
    id: &SpaceId,
    event: SpaceEvent,
    cause: Option<EventCause>,
    error: Option<&str>,
) -> Result<()> {
    let Some(space) = Space::read(db, id, &event)? else {
        return Ok(());
    };
    if workspaces_only(&event) && space.worktree.is_none() {
        return Ok(());
    }
    store_space_event(db, &space.details(id, event, cause, error))
}

/// Store `details`, an event built whole, as [`append_caused`] stores the
/// one it builds.
pub(crate) fn store_space_event(db: &Connection, details: &EventDetails) -> Result<()> {
    insert(db, &Row::space_event(details))
}

/// The workspace the workspace `id` builds on, as an event names it.
pub fn base_of(db: &Connection, id: &SpaceId) -> Result<Option<WorkspaceRef>> {
    Ok(db
        .query_row(
            "SELECT base.id,spaces.record AS space_record,base.branch FROM workspaces stacked
                JOIN workspaces base ON base.id=stacked.base_workspace_id
                JOIN spaces ON spaces.id=base.id
                WHERE stacked.id=?1",
            [id],
            |row| {
                Ok(WorkspaceRef {
                    id: row.get(0)?,
                    name: crate::space_records::name(row, "space_record")?,
                    branch: row.get(2)?,
                })
            },
        )
        .optional()?)
}

/// The workspace `id` as an event names it, while it has its record.
fn workspace_ref(db: &Connection, id: &SpaceId) -> Result<Option<WorkspaceRef>> {
    Ok(db
        .query_row(
            "SELECT workspaces.id,spaces.record AS space_record,workspaces.branch
                FROM workspaces JOIN spaces USING(id) WHERE id=?1",
            [id],
            |row| {
                Ok(WorkspaceRef {
                    id: row.get(0)?,
                    name: crate::space_records::name(row, "space_record")?,
                    branch: row.get(2)?,
                })
            },
        )
        .optional()?)
}

/// Give the journaled creation of the workspace `id` the ref it started
/// from, `base_ref`, which its setup records after the creation.
pub fn amend_created_base(db: &Connection, id: &SpaceId, base_ref: &str) -> Result<()> {
    let created: Option<(i64, Json<EventRecord>)> = db
        .query_row(
            "SELECT id,record FROM space_events WHERE space_id=?1 AND kind=?2
                ORDER BY id DESC LIMIT 1",
            params![id, EventKind::Created],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((row, JournalRecord::Space(mut details))) =
        created.map(|(row, record)| (row, record.into_inner()))
    else {
        return Ok(());
    };
    if let SpaceEvent::Created {
        base_ref: recorded, ..
    } = &mut details.event
    {
        *recorded = Some(base_ref.to_owned());
    }
    db.execute(
        "UPDATE space_events SET record=?2 WHERE id=?1",
        params![row, Json::<EventRecord>::new(JournalRecord::Space(details))],
    )?;
    Ok(())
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
    insert(db, &Row::shoal_event(details))
}

fn insert(db: &Connection, row: &Row<'_>) -> Result<()> {
    db.execute(
        "INSERT INTO space_events(space_id,kind,bulk,repository_id,child_id,record)
            VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            row.space_id,
            row.kind,
            row.bulk,
            row.repository_id,
            row.child_id,
            row.record
        ],
    )?;
    Ok(())
}

/// A journal row: the event's record, with the columns its queries filter
/// on.
struct Row<'a> {
    space_id: Option<&'a SpaceId>,
    kind: &'static str,
    bulk: bool,
    repository_id: Option<&'a RepositoryId>,
    child_id: Option<&'a SpaceId>,
    record: Json<EventRecord>,
}

impl<'a> Row<'a> {
    fn shoal_event(details: &ShoalEventDetails) -> Self {
        Self {
            space_id: None,
            kind: details.kind.as_str(),
            bulk: false,
            repository_id: None,
            child_id: None,
            record: Json::new(JournalRecord::Shoal(details.clone())),
        }
    }

    fn space_event(details: &'a EventDetails) -> Self {
        Self {
            space_id: Some(&details.space_id),
            kind: details.kind().as_str(),
            bulk: details.event.is_bulk(),
            repository_id: details.repository_id.as_ref(),
            child_id: details.event.child().map(|child| &child.id),
            record: Json::new(JournalRecord::Space(Box::new(details.clone()))),
        }
    }

    fn file_event(details: &'a FileEventDetails) -> Self {
        Self {
            space_id: Some(&details.space_id),
            kind: details.kind.as_str(),
            bulk: false,
            repository_id: details.repository_id.as_ref(),
            child_id: None,
            record: Json::new(JournalRecord::File(Box::new(details.clone()))),
        }
    }
}

/// What an event records of its space.
struct Space {
    worktree: Option<EventWorktree>,
    repository_id: Option<RepositoryId>,
    name: SpaceName,
}

impl Space {
    /// The space `id` as it is now, as `event` records it: a branch change
    /// names the branch the workspace observed. None once it is gone.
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
