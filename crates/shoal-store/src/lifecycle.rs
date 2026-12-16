//! Where a workspace's lifecycle stands, and the reservation that holds it
//! in a transient state, which excludes every other operation. `shoal-spaces`
//! writes the lifecycle.
use std::sync::Arc;

use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::state::WorkspaceState;

use crate::space_records::{BY_WORKTREE, SpaceKind};
use crate::watches::{Interest, Route, Watch};
use crate::workspace_records::WorkspaceKind;
use crate::write::{CommitFlag, Write};
use crate::{Key, State, Store};

/// How many times a workspace's lifecycle state has changed, which the
/// store counts on each change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(i64);

pub struct Lifecycle {
    pub state: WorkspaceState,
    pub generation: Generation,
}

struct WorkingSpaces;

impl Route for WorkingSpaces {
    type Source = WorkspaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .flat_map(|state| state.find::<SpaceKind>(&BY_WORKTREE, key))
            .map(|space| Key::new(space.id.as_str()))
            .collect()
    }
}

pub fn watch(store: &Store, id: &SpaceId) -> Watch {
    let key = Key::new(id.as_str());
    store.watch_records([
        Interest::one::<SpaceKind>(key.clone()),
        Interest::one::<WorkingSpaces>(key),
    ])
}

/// Whether the worktree the space `id` works in is recorded in `state`.
pub fn in_state(db: &State, id: &SpaceId, state: WorkspaceState) -> bool {
    crate::spaces::workspace_state(db, id) == Some(state)
}

/// Where the lifecycle of the worktree the space `id` works in stands,
/// while it has one.
pub fn lifecycle(state: &State, id: &SpaceId) -> Option<Lifecycle> {
    worktree_lifecycle(state, &crate::spaces::worktree_of(state, id)?)
}

/// Where the lifecycle of the worktree `id` stands, while it exists.
pub fn worktree_lifecycle(state: &State, id: &WorktreeId) -> Option<Lifecycle> {
    let workspace = crate::spaces::worktree_row(state, id)?;
    Some(Lifecycle {
        state: workspace.state,
        generation: Generation(workspace.record.lifecycle_generation),
    })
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
#[must_use = "dropped before it ends, the reservation fails its workspace"]
pub struct Reservation {
    worktree: WorktreeId,
    held: WorkspaceState,
    previous: WorkspaceState,
    generation: Generation,
    /// Whether the transaction that made it committed. One that rolled back
    /// held nothing, and its generation may come back on a later hold.
    made: CommitFlag,
    abandon: Option<Arc<dyn Abandon>>,
}

impl Reservation {
    /// The reservation of the worktree `worktree`, which a move in `tx`
    /// just took from `previous` to `held` at `generation`. Only the crate
    /// that writes the lifecycle makes one, as it makes that move.
    pub fn new(
        tx: &Write<'_>,
        worktree: WorktreeId,
        held: WorkspaceState,
        previous: WorkspaceState,
        generation: Generation,
        abandon: Arc<dyn Abandon>,
    ) -> Self {
        Self {
            worktree,
            held,
            previous,
            generation,
            made: tx.committed(),
            abandon: Some(abandon),
        }
    }

    pub fn worktree(&self) -> &WorktreeId {
        &self.worktree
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
            .field("worktree", &self.worktree)
            .field("held", &self.held)
            .field("previous", &self.previous)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}
