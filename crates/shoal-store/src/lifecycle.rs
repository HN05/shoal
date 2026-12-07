//! Where a workspace's lifecycle stands, and the reservation that holds it
//! in a transient state, which excludes every other operation. `shoal-spaces`
//! writes the lifecycle.
use std::sync::Arc;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::records::Json;
use crate::workspace_records::WorkspaceRecord;
use crate::write::{CommitFlag, Write};

/// How many times a workspace's lifecycle state has changed, which the
/// store counts on each change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(i64);

pub struct Lifecycle {
    pub state: WorkspaceState,
    pub generation: Generation,
}

/// Whether the workspace `id` is recorded in `state`.
pub fn in_state(db: &Connection, id: &SpaceId, state: WorkspaceState) -> Result<bool> {
    crate::exists(
        db,
        "SELECT 1 FROM workspaces WHERE id=?1 AND state=?2",
        rusqlite::params![id, state],
    )
}

/// Where the lifecycle of the workspace `id` stands, while it exists.
pub fn lifecycle(db: &Connection, id: &SpaceId) -> Result<Option<Lifecycle>> {
    Ok(db
        .query_row(
            "SELECT state, record FROM workspaces WHERE id=?1",
            [id],
            |row| {
                let stored = row.get::<_, Json<WorkspaceRecord>>(1)?.into_inner();
                Ok(Lifecycle {
                    state: row.get(0)?,
                    generation: Generation(stored.lifecycle_generation),
                })
            },
        )
        .optional()?)
}

/// What a reservation dropped before it ended does with its workspace,
/// which the crate that writes the lifecycle supplies.
pub trait Abandon: Send + Sync {
    /// The operation that held `reservation` ended without moving its
    /// workspace on, as when its work panicked. It may run on any thread,
    /// such as the store's, where a failed transaction drops it.
    fn abandoned(&self, reservation: &Reservation);
}

/// A transient state a lifecycle operation holds a workspace in, which
/// only the operation's finish moves it out of again. A removal that
/// deletes the workspace ends it instead. Dropped before it ends, once the
/// transaction that made it committed, it hands the workspace to its
/// [`Abandon`], so that none stays held with no operation running.
#[must_use = "the workspace stays in its transient state until its finish moves it on"]
pub struct Reservation {
    id: SpaceId,
    held: WorkspaceState,
    previous: WorkspaceState,
    generation: Generation,
    /// Whether the transaction that made it committed. One that rolled back
    /// held nothing, and its generation may come back on a later hold.
    made: CommitFlag,
    abandon: Option<Arc<dyn Abandon>>,
}

impl Reservation {
    /// The reservation of the workspace `id`, which a move in `tx` just
    /// took from `previous` to `held` at `generation`. Only the crate that
    /// writes the lifecycle makes one, as it makes that move.
    pub fn new(
        tx: &Write<'_>,
        id: SpaceId,
        held: WorkspaceState,
        previous: WorkspaceState,
        generation: Generation,
        abandon: Arc<dyn Abandon>,
    ) -> Self {
        Self {
            id,
            held,
            previous,
            generation,
            made: tx.committed(),
            abandon: Some(abandon),
        }
    }

    pub fn id(&self) -> &SpaceId {
        &self.id
    }

    /// The state the workspace is held in.
    pub fn held(&self) -> WorkspaceState {
        self.held
    }

    /// The state the workspace held before.
    pub fn previous(&self) -> WorkspaceState {
        self.previous
    }

    /// The workspace's generation once the reservation's move took it, so
    /// that a later operation's hold of the same state tells apart.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// End the reservation once the transaction that moved its workspace on,
    /// or deleted it, committed.
    pub fn end(mut self) {
        self.abandon = None;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(abandon) = self.abandon.take()
            && self.made.get()
        {
            abandon.abandoned(self);
        }
    }
}

impl std::fmt::Debug for Reservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reservation")
            .field("id", &self.id)
            .field("held", &self.held)
            .field("previous", &self.previous)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}
