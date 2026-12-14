//! The daemon's gates, each of which orders side effects outside the store,
//! such as Git, simctl and file writes, or the daemon's exits. What orders
//! changes to stored state is a [claim](crate::claims).
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use std::sync::Arc;

use anyhow::Result;

use crate::protocol::{ErrorCode, Exit};
use tokio::sync::{
    Mutex, MutexGuard, Notify, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard,
    RwLock, RwLockReadGuard, watch,
};

pub use held::Held;
use keyed::Keyed;

mod held;
mod keyed;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Gates {
    background_operations: Arc<RwLock<()>>,
    /// The exits that wait for work in progress, holding back new work.
    held_back: Arc<watch::Sender<Holds>>,
    /// Whether an exit that waited holds operations off until the daemon
    /// has exited.
    exit_quiet: Arc<watch::Sender<bool>>,
    checkpoints: Mutex<()>,
    checkpoint_waiters: Notify,
    repository_waiters: Keyed<Notify>,
    simulators: Mutex<()>,
    containers: Keyed<Mutex<()>>,
    edits: Keyed<Mutex<()>>,
    proposal_files: Mutex<()>,
    git: Keyed<Mutex<()>>,
    fetches: Keyed<Mutex<()>>,
    message_files: Keyed<Mutex<()>>,
    forge_hosts: Keyed<Mutex<()>>,
}

pub type Gate = Held<OwnedMutexGuard<()>>;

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

    /// Refuse, as [`Exiting`], to start work while an exit holds it back.
    pub fn admit(&self) -> Result<(), Exiting> {
        self.exiting().map_or(Ok(()), Err)
    }

    /// Order checkpoint records and refs against expiry, so a ref is never
    /// deleted between its record and its write. Hold it only for those
    /// steps, since removal takes checkpoints under the repository's Git gate.
    pub async fn lock_checkpoints(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait(
            "checkpoints",
            on_contention(self.checkpoints.lock(), || {
                self.checkpoint_waiters.notify_waiters()
            }),
        )
        .await
    }

    /// Serialize every simctl transition.
    pub async fn lock_simulators(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait("simulators", self.simulators.lock()).await
    }

    /// Serialize the `compose` calls on the project of the workspace `id`,
    /// with the record each one changes.
    pub async fn lock_containers(&self, id: &SpaceId) -> Gate {
        let gate = self.containers.gate(id.as_str());
        held::wait("containers", gate.lock_owned()).await
    }

    /// Serialize recording the edits of the space `id`'s agent, each of
    /// which diffs against the snapshot its worktree's last one left.
    pub async fn lock_edits(&self, id: &SpaceId) -> Gate {
        let gate = self.edits.gate(id.as_str());
        held::wait("edits", gate.lock_owned()).await
    }

    /// [`Self::lock_simulators`] when no transition is in progress.
    pub fn try_lock_simulators(&self) -> Option<Held<MutexGuard<'_, ()>>> {
        let guard = self.simulators.try_lock().ok()?;
        Some(held::hold("simulators", guard))
    }

    /// Order copying a proposal's files and storing it against pruning, so
    /// pruning never deletes the copies of a proposal not yet stored.
    pub async fn lock_proposal_files(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait("proposal_files", self.proposal_files.lock()).await
    }

    /// Hold the repository's gate for ref updates and worktree creation and
    /// removal, without checking that the repository is available. Callers
    /// must not already hold it.
    pub async fn lock_git(&self, repository_id: &RepositoryId) -> Gate {
        self.wait_for_repository_gate("git", &self.git, repository_id)
            .await
    }

    /// Hold the repository's fetch gate while a sync fetches its remotes, so
    /// syncs of one repository never overlap and moving or removing its
    /// directory waits for the fetch, while commands that take only the Git
    /// gate do not. Callers take it before the Git gate.
    pub async fn lock_fetch(&self, repository_id: &RepositoryId) -> Gate {
        self.wait_for_repository_gate("fetch", &self.fetches, repository_id)
            .await
    }

    async fn wait_for_repository_gate(
        &self,
        name: &'static str,
        gates: &Keyed<Mutex<()>>,
        id: &RepositoryId,
    ) -> Gate {
        let gate = gates.gate(id.as_str());
        let interrupt = || self.repository_waiters.gate(id.as_str()).notify_waiters();
        held::wait(name, on_contention(gate.lock_owned(), interrupt)).await
    }

    /// Subscribe before taking any gate so a caller queued during ref
    /// expiry also interrupts the prune.
    pub fn prune_interruption(&self, id: &RepositoryId) -> impl Future<Output = ()> + Send + '_ {
        let repository = self.repository_waiters.gate(id.as_str()).notified_owned();
        let checkpoints = self.checkpoint_waiters.notified();
        async move {
            tokio::select! {
                () = repository => (),
                () = checkpoints => (),
            }
        }
    }

    pub async fn lock_background_fetch(&self, id: &RepositoryId) -> Gate {
        let gate = self.fetches.gate(id.as_str());
        held::wait("fetch", gate.lock_owned()).await
    }

    pub fn try_lock_fetch(&self, id: &RepositoryId) -> Option<Gate> {
        let guard = self.fetches.gate(id.as_str()).try_lock_owned().ok()?;
        Some(held::hold("fetch", guard))
    }

    /// [`Self::lock_git`] when nothing holds the gate.
    pub fn try_lock_git(&self, repository_id: &RepositoryId) -> Option<Gate> {
        let guard = self
            .git
            .gate(repository_id.as_str())
            .try_lock_owned()
            .ok()?;
        Some(held::hold("git", guard))
    }

    /// The Git gate of `repository_id`, for tests that count who waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn git_gate(&self, repository_id: &RepositoryId) -> Arc<Mutex<()>> {
        self.git.gate(repository_id.as_str())
    }

    /// Order keeping the files attached to a repository's agent messages,
    /// from copying them through queueing or discarding the message, against
    /// other sends, workspace removal and moving the repository's directory,
    /// so a queued message names copies that exist where it says. Callers
    /// holding the repository's Git gate take it after that one.
    pub async fn lock_message_files(&self, repository_id: &RepositoryId) -> Gate {
        let gate = self.message_files.gate(repository_id.as_str());
        held::wait("message_files", gate.lock_owned()).await
    }

    /// [`Self::lock_message_files`] for the files of the chats without a
    /// repository, whose key no repository ID takes.
    pub async fn lock_outside_message_files(&self) -> Gate {
        let gate = self.message_files.gate("");
        held::wait("message_files", gate.lock_owned()).await
    }

    /// The attached-files gate of `repository_id`, for tests that count who
    /// waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn message_files_gate(&self, repository_id: &RepositoryId) -> Arc<Mutex<()>> {
        self.message_files.gate(repository_id.as_str())
    }

    /// Hold `host`'s gate, so concurrent first lookups ask a forge host once.
    pub async fn lock_forge_host(&self, host: &str) -> Gate {
        let gate = self.forge_hosts.gate(host);
        held::wait("forge_host", gate.lock_owned()).await
    }

    /// The gate of `host`, for tests that count who waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forge_host_gate(&self, host: &str) -> Arc<Mutex<()>> {
        self.forge_hosts.gate(host)
    }
}

async fn on_contention<G>(lock: impl Future<Output = G>, notify: impl FnOnce()) -> G {
    let mut lock = std::pin::pin!(lock);
    match futures_util::poll!(&mut lock) {
        std::task::Poll::Ready(guard) => guard,
        std::task::Poll::Pending => {
            notify();
            lock.await
        }
    }
}
