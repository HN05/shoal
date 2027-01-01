//! The daemon's gates, each of which orders side effects outside the store,
//! such as Git, simctl and file writes, or the daemon's exits. What orders
//! changes to stored state is a [claim](crate::claims).
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use std::{panic::Location, sync::Arc};

use anyhow::Result;

use crate::protocol::{ErrorCode, Exit};
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock, RwLockReadGuard, watch};

pub use held::Gate;
use held::Tracked;
use keyed::Keyed;

mod held;
mod keyed;
#[cfg(test)]
mod tests;
mod waits;

/// Give callers time to inspect a live wait before ending the request.
pub const REVIEW_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

#[derive(Default)]
pub struct Gates {
    background_operations: Arc<RwLock<()>>,
    /// The exits that wait for work in progress, holding back new work.
    held_back: Arc<watch::Sender<Holds>>,
    /// Whether an exit that waited holds operations off until the daemon
    /// has exited.
    exit_quiet: Arc<watch::Sender<bool>>,
    waits: waits::Waits,
    checkpoints: Arc<Tracked>,
    simulators: Arc<Tracked>,
    containers: Keyed<Tracked>,
    edits: Keyed<Tracked>,
    place_labels: Keyed<Tracked>,
    proposal_files: Arc<Tracked>,
    git: Keyed<Tracked>,
    repository_paths: Keyed<Tracked>,
    fetches: Keyed<Tracked>,
    message_files: Keyed<Tracked>,
    forge_hosts: Keyed<Tracked>,
}

/// The daemon holds back new work until it exits: a restart's next daemon
/// takes the request, which [`ErrorCode::Exiting`] tells its client, while
/// a stop leaves none to take it.
#[derive(Debug)]
pub struct Exiting {
    pub exit: Exit,
}

impl Exiting {
    /// The code the daemon refuses a request with.
    pub fn code(&self) -> ErrorCode {
        match self.exit {
            Exit::Restart => ErrorCode::Exiting,
            Exit::Stop => ErrorCode::OperationFailed,
        }
    }
}

impl std::fmt::Display for Exiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.exit {
            Exit::Restart => "the daemon is about to restart and starts no new work; send the request again once it is back",
            Exit::Stop => "the daemon is about to stop and starts no new work; run the command again once a daemon runs",
        })
    }
}

impl std::error::Error for Exiting {}

/// Operations held off for an exit that waited, until it drops.
pub struct ExitQuiescence {
    exit_quiet: Arc<watch::Sender<bool>>,
    _quiescence: OwnedRwLockWriteGuard<()>,
}

impl Drop for ExitQuiescence {
    fn drop(&mut self) {
        self.exit_quiet.send_replace(false);
    }
}

/// How many exits of each kind hold back new work.
#[derive(Debug, Default, Clone, Copy)]
struct Holds {
    stops: usize,
    restarts: usize,
}

impl Holds {
    fn count(&mut self, exit: Exit) -> &mut usize {
        match exit {
            Exit::Stop => &mut self.stops,
            Exit::Restart => &mut self.restarts,
        }
    }

    /// The exit new work is refused for, a stop before a restart, since no
    /// daemon follows it.
    fn exiting(self) -> Option<Exiting> {
        let exit = match self {
            Holds { stops: 1.., .. } => Exit::Stop,
            Holds { restarts: 1.., .. } => Exit::Restart,
            Holds { .. } => return None,
        };
        Some(Exiting { exit })
    }
}

/// New work held back for an exit that waits, until it drops; work starts
/// again once every such exit has dropped its hold.
pub struct HeldBack {
    held_back: Arc<watch::Sender<Holds>>,
    exit: Exit,
}

impl Drop for HeldBack {
    fn drop(&mut self) {
        (self.held_back).send_modify(|holds| *holds.count(self.exit) -= 1);
    }
}

impl Gates {
    pub fn slow_waits(
        &self,
        reaches: impl Fn(&SpaceId) -> bool,
    ) -> Vec<shoal_protocol::slow_units::SlowUnit> {
        self.waits.snapshots(reaches)
    }

    /// Cover a background operation, so a daemon update can quiesce
    /// operations without cancelling hooks or mutations already in progress.
    pub async fn operation(&self) -> RwLockReadGuard<'_, ()> {
        self.background_operations.read().await
    }

    /// [`Self::operation`] for a background pass that starts work an exit
    /// would cut off, such as a cleanup sweep, which waits to start while an
    /// exit holds such work back.
    pub async fn background_pass(&self) -> RwLockReadGuard<'_, ()> {
        let mut held_back = self.held_back.subscribe();
        // The sender lives as long as the gates.
        let _ = held_back.wait_for(|holds| holds.exiting().is_none()).await;
        self.background_operations.read().await
    }

    /// [`Self::operation`] for a guard that outlives the borrow.
    pub async fn owned_operation(&self) -> OwnedRwLockReadGuard<()> {
        self.background_operations.clone().read_owned().await
    }

    /// [`Self::operation`] unless an update is quiescing operations.
    pub fn try_operation(&self) -> Option<RwLockReadGuard<'_, ()>> {
        self.background_operations.try_read().ok()
    }

    /// [`Self::owned_operation`] unless an update is quiescing operations.
    pub fn try_owned_operation(&self) -> Option<OwnedRwLockReadGuard<()>> {
        self.background_operations.clone().try_read_owned().ok()
    }

    /// Hold off every background operation once those in progress finish.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn quiesce(&self) -> OwnedRwLockWriteGuard<()> {
        self.background_operations.clone().write_owned().await
    }

    /// Hold off every background operation, when none is in progress.
    pub fn try_quiesce(&self) -> Option<OwnedRwLockWriteGuard<()>> {
        self.background_operations.clone().try_write_owned().ok()
    }

    /// Keep `quiescence` until the daemon has exited, for an exit that
    /// waited, which [`Self::operation_unless_exiting`] tells apart from a
    /// passing attempt to quiesce.
    pub fn keep_for_exit(&self, quiescence: OwnedRwLockWriteGuard<()>) -> ExitQuiescence {
        self.exit_quiet.send_replace(true);
        ExitQuiescence {
            exit_quiet: self.exit_quiet.clone(),
            _quiescence: quiescence,
        }
    }

    /// [`Self::owned_operation`], or `None` once an exit that waited holds
    /// operations off until the daemon has exited.
    pub async fn operation_unless_exiting(&self) -> Option<OwnedRwLockReadGuard<()>> {
        let mut exit_quiet = self.exit_quiet.subscribe();
        tokio::select! {
            operation = self.owned_operation() => Some(operation),
            _ = exit_quiet.wait_for(|quiet| *quiet) => None,
        }
    }

    /// Hold back the background passes and requests that start work an
    /// `exit` would cut off, until the guard drops, so that work in progress
    /// can end before the daemon exits.
    pub fn hold_back(&self, exit: Exit) -> HeldBack {
        (self.held_back).send_modify(|holds| *holds.count(exit) += 1);
        HeldBack {
            held_back: self.held_back.clone(),
            exit,
        }
    }

    /// The exit that holds back new work, when one does.
    pub fn exiting(&self) -> Option<Exiting> {
        self.held_back.borrow().exiting()
    }

    /// Wait until an exit holds back new work.
    pub async fn exit_begins(&self) {
        let mut held_back = self.held_back.subscribe();
        // The gates own the sender, so the wait never fails.
        let _ = held_back.wait_for(|holds| holds.exiting().is_some()).await;
    }

    /// Refuse, as [`Exiting`], to start work while an exit holds it back.
    pub fn admit(&self) -> Result<(), Exiting> {
        self.exiting().map_or(Ok(()), Err)
    }

    /// Order checkpoint records and refs against expiry, so a ref is never
    /// deleted between its record and its write. Hold it only for those
    /// steps, since removal takes checkpoints under the repository's Git gate.
    #[track_caller]
    pub fn lock_checkpoints(&self) -> impl Future<Output = Gate> {
        self.checkpoints
            .clone()
            .wait("checkpoints", &self.waits, Location::caller())
    }

    /// Serialize every simctl transition.
    #[track_caller]
    pub fn lock_simulators(&self) -> impl Future<Output = Gate> {
        self.simulators
            .clone()
            .wait("simulators", &self.waits, Location::caller())
    }

    /// Serialize the `compose` calls on the project of the workspace `id`,
    /// with the record each one changes.
    #[track_caller]
    pub fn lock_containers(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.containers.gate(id.as_str());
        gate.wait("containers", &self.waits, Location::caller())
    }

    /// Serialize recording the edits of the space `id`'s agent, each of
    /// which diffs against the snapshot its worktree's last one left.
    #[track_caller]
    pub fn lock_edits(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.edits.gate(id.as_str());
        gate.wait("edits", &self.waits, Location::caller())
    }

    /// Serialize relabelling the places of the space `id`, each of which
    /// reads the space's name and then writes it to terminal hosts.
    #[track_caller]
    pub fn lock_place_labels(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.place_labels.gate(id.as_str());
        gate.wait("place_labels", &self.waits, Location::caller())
    }

    /// [`Self::lock_simulators`] when no transition is in progress.
    #[track_caller]
    pub fn try_lock_simulators(&self) -> Option<Gate> {
        self.simulators.clone().try_hold("simulators")
    }

    /// Order copying a proposal's files and storing it against pruning, so
    /// pruning never deletes the copies of a proposal not yet stored.
    #[track_caller]
    pub fn lock_proposal_files(&self) -> impl Future<Output = Gate> {
        self.proposal_files
            .clone()
            .wait("proposal_files", &self.waits, Location::caller())
    }

    /// Hold the repository's gate for ref updates and worktree creation and
    /// removal, without checking that the repository is available. Callers
    /// must not already hold it.
    #[track_caller]
    pub fn lock_git(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.git.gate(repository_id.as_str());
        gate.wait("git", &self.waits, Location::caller())
    }

    pub fn git_contention(&self, repository: &RepositoryId) -> String {
        self.git.gate(repository.as_str()).description("Git gate")
    }

    /// Pin the checkout path during object scans. Moves and removals
    /// take this before the fetch and Git gates.
    #[track_caller]
    pub fn lock_repository_path(&self, id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.repository_paths.gate(id.as_str());
        gate.wait("repository_path", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn try_lock_repository_path(&self, id: &RepositoryId) -> Option<Gate> {
        self.repository_paths
            .gate(id.as_str())
            .try_hold("repository_path")
    }

    /// Hold the repository's fetch gate while a sync fetches its remotes, so
    /// syncs of one repository never overlap and moving or removing its
    /// directory waits for the fetch, while commands that take only the Git
    /// gate do not. Callers take it before the Git gate.
    #[track_caller]
    pub fn lock_fetch(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.fetches.gate(repository_id.as_str());
        gate.wait("fetch", &self.waits, Location::caller())
    }

    /// [`Self::lock_git`] when nothing holds the gate.
    #[track_caller]
    pub fn try_lock_git(&self, repository_id: &RepositoryId) -> Option<Gate> {
        self.git.gate(repository_id.as_str()).try_hold("git")
    }

    /// The Git gate of `repository_id`, for tests that count who waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn git_gate(&self, repository_id: &RepositoryId) -> Arc<Tracked> {
        self.git.gate(repository_id.as_str())
    }

    /// Order keeping the files attached to a repository's agent messages,
    /// from copying them through queueing or discarding the message, against
    /// other sends, workspace removal and moving the repository's directory,
    /// so a queued message names copies that exist where it says. Callers
    /// holding the repository's Git gate take it after that one.
    #[track_caller]
    pub fn lock_message_files(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.message_files.gate(repository_id.as_str());
        gate.wait("message_files", &self.waits, Location::caller())
    }

    /// [`Self::lock_message_files`] for the files of the chats without a
    /// repository, whose key no repository ID takes.
    #[track_caller]
    pub fn lock_outside_message_files(&self) -> impl Future<Output = Gate> {
        let gate = self.message_files.gate("");
        gate.wait("message_files", &self.waits, Location::caller())
    }

    /// The attached-files gate of `repository_id`, for tests that count who
    /// waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn message_files_gate(&self, repository_id: &RepositoryId) -> Arc<Tracked> {
        self.message_files.gate(repository_id.as_str())
    }

    /// Hold `host`'s gate, so concurrent first lookups ask a forge host once.
    #[track_caller]
    pub fn lock_forge_host(&self, host: &str) -> impl Future<Output = Gate> {
        let gate = self.forge_hosts.gate(host);
        gate.wait("forge_host", &self.waits, Location::caller())
    }

    /// The gate of `host`, for tests that count who waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forge_host_gate(&self, host: &str) -> Arc<Tracked> {
        self.forge_hosts.gate(host)
    }
}
