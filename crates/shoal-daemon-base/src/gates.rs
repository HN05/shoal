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

pub const REVIEW_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

#[derive(Default)]
pub struct Gates {
    background_operations: Arc<RwLock<()>>,
    held_back: Arc<watch::Sender<Holds>>,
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

#[derive(Debug)]
pub struct Exiting {
    pub exit: Exit,
}

impl Exiting {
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

pub struct ExitQuiescence {
    exit_quiet: Arc<watch::Sender<bool>>,
    _quiescence: OwnedRwLockWriteGuard<()>,
}

impl Drop for ExitQuiescence {
    fn drop(&mut self) {
        self.exit_quiet.send_replace(false);
    }
}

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

    fn exiting(self) -> Option<Exiting> {
        let exit = match self {
            Holds { stops: 1.., .. } => Exit::Stop,
            Holds { restarts: 1.., .. } => Exit::Restart,
            Holds { .. } => return None,
        };
        Some(Exiting { exit })
    }
}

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

    pub async fn operation(&self) -> RwLockReadGuard<'_, ()> {
        self.background_operations.read().await
    }

    pub async fn background_pass(&self) -> RwLockReadGuard<'_, ()> {
        let mut held_back = self.held_back.subscribe();
        // The sender lives as long as the gates.
        let _ = held_back.wait_for(|holds| holds.exiting().is_none()).await;
        self.background_operations.read().await
    }

    pub async fn owned_operation(&self) -> OwnedRwLockReadGuard<()> {
        self.background_operations.clone().read_owned().await
    }

    pub fn try_operation(&self) -> Option<RwLockReadGuard<'_, ()>> {
        self.background_operations.try_read().ok()
    }

    pub fn try_owned_operation(&self) -> Option<OwnedRwLockReadGuard<()>> {
        self.background_operations.clone().try_read_owned().ok()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn quiesce(&self) -> OwnedRwLockWriteGuard<()> {
        self.background_operations.clone().write_owned().await
    }

    pub fn try_quiesce(&self) -> Option<OwnedRwLockWriteGuard<()>> {
        self.background_operations.clone().try_write_owned().ok()
    }

    pub fn keep_for_exit(&self, quiescence: OwnedRwLockWriteGuard<()>) -> ExitQuiescence {
        self.exit_quiet.send_replace(true);
        ExitQuiescence {
            exit_quiet: self.exit_quiet.clone(),
            _quiescence: quiescence,
        }
    }

    pub async fn operation_unless_exiting(&self) -> Option<OwnedRwLockReadGuard<()>> {
        let mut exit_quiet = self.exit_quiet.subscribe();
        tokio::select! {
            operation = self.owned_operation() => Some(operation),
            _ = exit_quiet.wait_for(|quiet| *quiet) => None,
        }
    }

    pub fn hold_back(&self, exit: Exit) -> HeldBack {
        (self.held_back).send_modify(|holds| *holds.count(exit) += 1);
        HeldBack {
            held_back: self.held_back.clone(),
            exit,
        }
    }

    pub fn exiting(&self) -> Option<Exiting> {
        self.held_back.borrow().exiting()
    }

    pub async fn exit_begins(&self) {
        let mut held_back = self.held_back.subscribe();
        // The gates own the sender, so the wait never fails.
        let _ = held_back.wait_for(|holds| holds.exiting().is_some()).await;
    }

    pub fn admit(&self) -> Result<(), Exiting> {
        self.exiting().map_or(Ok(()), Err)
    }

    /// Hold it only to order checkpoint records and refs against expiry, since
    /// removal takes checkpoints under the repository's Git gate.
    #[track_caller]
    pub fn lock_checkpoints(&self) -> impl Future<Output = Gate> {
        self.checkpoints
            .clone()
            .wait("checkpoints", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn lock_simulators(&self) -> impl Future<Output = Gate> {
        self.simulators
            .clone()
            .wait("simulators", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn lock_containers(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.containers.gate(id.as_str());
        gate.wait("containers", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn lock_edits(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.edits.gate(id.as_str());
        gate.wait("edits", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn lock_place_labels(&self, id: &SpaceId) -> impl Future<Output = Gate> {
        let gate = self.place_labels.gate(id.as_str());
        gate.wait("place_labels", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn try_lock_simulators(&self) -> Option<Gate> {
        self.simulators.clone().try_hold("simulators")
    }

    /// Hold it from copying a proposal's files until the proposal is stored, or
    /// pruning may delete the copies.
    #[track_caller]
    pub fn lock_proposal_files(&self) -> impl Future<Output = Gate> {
        self.proposal_files
            .clone()
            .wait("proposal_files", &self.waits, Location::caller())
    }

    /// Callers must not already hold it: the gate does not re-enter.
    #[track_caller]
    pub fn lock_git(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.git.gate(repository_id.as_str());
        gate.wait("git", &self.waits, Location::caller())
    }

    pub fn git_contention(&self, repository: &RepositoryId) -> String {
        self.git.gate(repository.as_str()).description("Git gate")
    }

    /// Moves and removals take this before the fetch and Git gates.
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

    /// Taken before the Git gate.
    #[track_caller]
    pub fn lock_fetch(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.fetches.gate(repository_id.as_str());
        gate.wait("fetch", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn try_lock_git(&self, repository_id: &RepositoryId) -> Option<Gate> {
        self.git.gate(repository_id.as_str()).try_hold("git")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn git_gate(&self, repository_id: &RepositoryId) -> Arc<Tracked> {
        self.git.gate(repository_id.as_str())
    }

    /// Callers holding the repository's Git gate take it after that one.
    #[track_caller]
    pub fn lock_message_files(&self, repository_id: &RepositoryId) -> impl Future<Output = Gate> {
        let gate = self.message_files.gate(repository_id.as_str());
        gate.wait("message_files", &self.waits, Location::caller())
    }

    #[track_caller]
    pub fn lock_outside_message_files(&self) -> impl Future<Output = Gate> {
        let gate = self.message_files.gate("");
        gate.wait("message_files", &self.waits, Location::caller())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn message_files_gate(&self, repository_id: &RepositoryId) -> Arc<Tracked> {
        self.message_files.gate(repository_id.as_str())
    }

    #[track_caller]
    pub fn lock_forge_host(&self, host: &str) -> impl Future<Output = Gate> {
        let gate = self.forge_hosts.gate(host);
        gate.wait("forge_host", &self.waits, Location::caller())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn forge_host_gate(&self, host: &str) -> Arc<Tracked> {
        self.forge_hosts.gate(host)
    }
}
