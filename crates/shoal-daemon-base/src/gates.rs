//! The daemon's gates, each of which orders one kind of change against the
//! changes that would conflict with it.
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use std::sync::Arc;

use anyhow::Result;

use crate::protocol::{ErrorCode, Exit};
use tokio::sync::{
    Mutex, MutexGuard, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock,
    RwLockReadGuard, watch,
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
    registry: Mutex<()>,
    checkpoints: Mutex<()>,
    simulators: Mutex<()>,
    containers: Keyed<Mutex<()>>,
    changes: Keyed<Mutex<()>>,
    proposal_files: Mutex<()>,
    announcements: Mutex<()>,
    git: Keyed<Mutex<()>>,
    creations: Keyed<Mutex<()>>,
    removal_records: Keyed<Mutex<()>>,
    fetches: Keyed<Mutex<()>>,
    message_files: Keyed<Mutex<()>>,
    forge_hosts: Keyed<Mutex<()>>,
    issue_assignees: Keyed<Mutex<()>>,
    resources: Keyed<RwLock<()>>,
    prs: Keyed<Mutex<()>>,
    /// Signalled when [`Self::try_lock_prs`] finds a gate held, so a test
    /// releases it only once a caller saw it held.
    #[cfg(any(test, feature = "test-support"))]
    pub pr_contention: tokio::sync::Notify,
}

#[derive(Debug, Clone, Copy)]
pub enum GuardMode {
    Shared,
    Exclusive,
}

/// The held PR gates of one or more workspaces.
pub struct PrGuard {
    _guards: Held<Vec<OwnedMutexGuard<()>>>,
}

/// A held gate of one key, such as a repository's Git gate.
pub type Gate = Held<OwnedMutexGuard<()>>;

pub enum ResourceGuard {
    Operation { _guard: OwnedRwLockReadGuard<()> },
    Hook { _guard: OwnedRwLockWriteGuard<()> },
}

/// Another resource operation in the space holds its resource guard,
/// such as a hook, so one that needs it fails now and may run once it ends.
#[derive(Debug)]
pub struct ResourcesBusy;

impl std::fmt::Display for ResourcesBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("space resource operation is in progress; retry when its hook finishes")
    }
}

impl std::error::Error for ResourcesBusy {}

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

    /// Serialize repository registration, removal, and local config changes.
    pub async fn lock_registry(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait("registry", self.registry.lock()).await
    }

    /// Order checkpoint records and refs against expiry, so a ref is never
    /// deleted between its record and its write. Hold it only for those
    /// steps, since removal takes checkpoints under the repository's Git gate.
    pub async fn lock_checkpoints(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait("checkpoints", self.checkpoints.lock()).await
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

    /// Serialize recording the changes of the space `id`'s agent, each of
    /// which diffs against the snapshot its worktree's last one left.
    pub async fn lock_changes(&self, id: &SpaceId) -> Gate {
        let gate = self.changes.gate(id.as_str());
        held::wait("changes", gate.lock_owned()).await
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

    /// Order announcing a thread or approval request against withdrawing
    /// it, so a withdrawn one is never announced afterwards.
    pub async fn lock_announcements(&self) -> Held<MutexGuard<'_, ()>> {
        held::wait("announcements", self.announcements.lock()).await
    }

    /// Hold the repository's gate for ref updates and worktree creation and
    /// removal, without checking that the repository is available. Callers
    /// must not already hold it.
    pub async fn lock_git(&self, repository_id: &RepositoryId) -> Gate {
        let gate = self.git.gate(repository_id.as_str());
        held::wait("git", gate.lock_owned()).await
    }

    /// Hold the creation gate of the new workspace `id` until creation
    /// settles it, so that creation can release the repository's Git gate
    /// before it clones the seed. Creation takes it while it still holds the
    /// Git gate under which it recorded the workspace.
    pub async fn lock_creation(&self, id: &SpaceId) -> Gate {
        let gate = self.creations.gate(id.as_str());
        held::wait("creation", gate.lock_owned()).await
    }

    /// Serialize reopening the removal record of the space `id` here
    /// against moving it to another machine, so one never runs while the
    /// other takes the record.
    pub async fn lock_removal_record(&self, id: &SpaceId) -> Gate {
        let gate = self.removal_records.gate(id.as_str());
        held::wait("removal_record", gate.lock_owned()).await
    }

    /// Wait until the creation of the workspace `id`, recorded in
    /// `repository_id`, has ended, or return at once when none runs.
    /// Callers must not hold the repository's Git gate.
    pub async fn wait_for_creation(&self, repository_id: &RepositoryId, id: &SpaceId) {
        // Under the Git gate, creation either has yet to record the
        // workspace or already holds its creation gate.
        let git = self.lock_git(repository_id).await;
        let creation = self.creations.gate(id.as_str());
        drop(git);
        drop(held::wait("creation", creation.lock()).await);
    }

    /// [`Self::wait_for_creation`] for a caller that holds the repository's
    /// Git gate, under which no creation of `id` starts. A creation under
    /// way holds its creation gate and never waits for the Git gate.
    pub async fn wait_for_creation_holding_git(&self, id: &SpaceId) {
        drop(self.lock_creation(id).await);
    }

    /// Hold the repository's fetch gate while a sync fetches its remotes, so
    /// syncs of one repository never overlap and moving or removing its
    /// directory waits for the fetch, while commands that take only the Git
    /// gate do not. Callers take it before the Git gate.
    pub async fn lock_fetch(&self, repository_id: &RepositoryId) -> Gate {
        let gate = self.fetches.gate(repository_id.as_str());
        held::wait("fetch", gate.lock_owned()).await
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

    /// Hold the gate of the issue `url`'s assignees, so assigning it for one
    /// space and taking back the assignment another dropped do not overlap.
    pub async fn lock_issue_assignees(&self, url: &str) -> Gate {
        let gate = self.issue_assignees.gate(url);
        held::wait("issue_assignees", gate.lock_owned()).await
    }

    /// Whether Shoal changes the issue `url`'s assignees, or waits to, so a
    /// poll may read the change before Shoal records it.
    pub fn issue_assignees_changing(&self, url: &str) -> bool {
        self.issue_assignees.in_use(url)
    }

    /// The gate of `host`, for tests that count who waits on it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forge_host_gate(&self, host: &str) -> Arc<Mutex<()>> {
        self.forge_hosts.gate(host)
    }

    /// Exclude lifecycle transitions and overlapping permit hooks in the
    /// workspace `id`: a hook takes it exclusively, an operation shared.
    pub fn resource_guard(&self, id: &SpaceId, mode: GuardMode) -> Result<ResourceGuard> {
        let gate = self.resources.gate(id.as_str());
        let guard = match mode {
            GuardMode::Exclusive => gate
                .try_write_owned()
                .map(|guard| ResourceGuard::Hook { _guard: guard }),
            GuardMode::Shared => gate
                .try_read_owned()
                .map(|guard| ResourceGuard::Operation { _guard: guard }),
        };
        guard.map_err(|_| ResourcesBusy.into())
    }

    /// Hold the PR gates of every workspace in `ids`, which order a
    /// workspace's item changes, links, completion and polls against its
    /// cleanup without making other workspaces wait. Callers lock them
    /// together, in ID order, and never take another while they hold one, so
    /// callers with overlapping sets cannot deadlock.
    pub async fn lock_prs<S: AsRef<str>>(&self, ids: impl IntoIterator<Item = S>) -> PrGuard {
        let gates = self.prs.gates(ids);
        let locked = async {
            let mut guards = Vec::new();
            for gate in gates {
                guards.push(gate.lock_owned().await);
            }
            guards
        };
        PrGuard {
            _guards: held::wait("prs", locked).await,
        }
    }

    /// [`Self::lock_prs`] when nothing holds any of the gates.
    pub fn try_lock_prs<S: AsRef<str>>(&self, ids: impl IntoIterator<Item = S>) -> Option<PrGuard> {
        let guards = self
            .prs
            .gates(ids)
            .into_iter()
            .map(|gate| gate.try_lock_owned().ok())
            .collect::<Option<_>>();
        #[cfg(any(test, feature = "test-support"))]
        if guards.is_none() {
            self.pr_contention.notify_one();
        }
        Some(PrGuard {
            _guards: held::hold("prs", guards?),
        })
    }

    /// How many PR gates someone holds or awaits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pr_gates_in_use(&self) -> usize {
        self.prs.len()
    }
}
