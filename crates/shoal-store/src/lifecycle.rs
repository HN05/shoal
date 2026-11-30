//! Where a workspace's lifecycle stands. A lifecycle operation holds the
//! workspace in a transient state, which excludes every other operation.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::Write;
use crate::transitions::Transition;

crate::lifecycle! {
    /// Where a workspace's lifecycle stands. An operation that holds it in a
    /// transient state does so through a [`Reservation`].
    pub WorkspaceLifecycle(WorkspaceState) in workspaces.state by id: SpaceId {
        Preparing => Ready, Failed, Removing;
        Ready => Preparing, Stopping, Removing, Reconciling, Restoring, Updating, Failed;
        Failed => Preparing, Stopping, Removing, Reconciling, Restoring, Updating, Ready;
        Stopping => Ready, Failed;
        Removing => Preparing, Ready, Failed;
        Reconciling => Ready, Failed;
        Restoring => Ready, Failed;
        Updating => Ready, Failed;
    }
}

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
            "SELECT state, lifecycle_generation FROM workspaces WHERE id=?1",
            [id],
            |row| {
                Ok(Lifecycle {
                    state: row.get(0)?,
                    generation: Generation(row.get(1)?),
                })
            },
        )
        .optional()?)
}

/// Move the workspace `id` to `to` with `error` while it holds one of
/// `from`. The error goes in the move's own statement, since the triggers
/// that journal a move read it there.
pub fn move_to(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<Transition<WorkspaceState>> {
    WorkspaceLifecycle::transition_with(tx, id, from, to, &[("error", &error)])
}

/// A transient state a lifecycle operation holds a workspace in, which only
/// [`finish`](Self::finish) moves it out of again. A removal that deletes
/// the workspace drops it instead.
#[must_use = "the workspace stays in its transient state until `finish` moves it on"]
#[derive(Debug)]
pub struct Reservation {
    id: SpaceId,
    held: WorkspaceState,
    previous: WorkspaceState,
}

/// What [`Reservation::hold`] found.
#[must_use]
#[derive(Debug)]
pub enum Hold {
    Held(Reservation),
    /// The workspace holds this state, which is none of those it is held
    /// from.
    Stale(WorkspaceState),
    Gone,
}

impl Reservation {
    /// Hold the workspace `id` in `held` while it holds one of `from`.
    pub fn hold(
        tx: &Write<'_>,
        id: &SpaceId,
        from: &[WorkspaceState],
        held: WorkspaceState,
    ) -> Result<Hold> {
        let Some(Lifecycle {
            state: previous, ..
        }) = lifecycle(tx, id)?
        else {
            return Ok(Hold::Gone);
        };
        Ok(match WorkspaceLifecycle::transition(tx, id, from, held)? {
            Transition::Moved => Hold::Held(Self {
                id: id.clone(),
                held,
                previous,
            }),
            Transition::Stale(current) => Hold::Stale(current),
            Transition::Gone => Hold::Gone,
        })
    }

    pub fn id(&self) -> &SpaceId {
        &self.id
    }

    /// The state the workspace held before.
    pub fn previous(&self) -> WorkspaceState {
        self.previous
    }

    /// Move the workspace on to `to`, recording `error`. A workspace that
    /// went, or that another operation already moved to `to`, needs
    /// nothing more; one another operation moved elsewhere is refused.
    pub fn finish(self, tx: &Write<'_>, to: WorkspaceState, error: Option<&str>) -> Result<()> {
        match move_to(tx, &self.id, &[self.held], to, error)? {
            Transition::Moved | Transition::Gone => Ok(()),
            Transition::Stale(current) if current == to => Ok(()),
            Transition::Stale(current) => {
                bail!("workspace is {current}, no longer {}", self.held)
            }
        }
    }
}

#[cfg(test)]
mod tests;
