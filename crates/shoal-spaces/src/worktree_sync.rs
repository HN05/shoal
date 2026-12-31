//! File sync between a worktree's home and its replicas.
//! `docs/design/spaces.md` (File sync) states the model.
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use anyhow::{Context as _, Result};
use backon::ExponentialBuilder;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::state::WorkspaceState;
use shoal_store::State;

use crate::replicas::{WorktreeCopy, records as replicas};

pub mod decide;
mod files;
mod holding;
mod home;
mod kept;
pub(crate) mod records;
mod replica;
mod running;
mod transfer;
pub mod waits;
mod watching;

pub use running::run;

/// A wait that cannot reach the other copy tries again, each machine at
/// its own times.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(std::time::Duration::from_secs(1))
        .with_max_delay(std::time::Duration::from_secs(30))
        .with_jitter()
}

/// One sync of a worktree runs at a time on a machine. A save the watcher
/// reports, or a change the home announces, asks for another.
#[derive(Default)]
pub(crate) struct Syncing {
    worktrees: Mutex<HashMap<WorktreeId, Arc<tokio::sync::Mutex<()>>>>,
    wanted: Mutex<Wanted>,
    nudged: tokio::sync::Notify,
    listeners: Mutex<HashMap<WorktreeId, Vec<Weak<Listener>>>>,
    answers: transfer::Answers,
}

type Listener = Mutex<Vec<(String, records::Content)>>;

/// The saves rounds set aside while it lasts.
pub(crate) struct Listening(Arc<Listener>);

impl Listening {
    fn set_aside(&self) -> Vec<(String, records::Content)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Default)]
struct Wanted {
    syncs: BTreeSet<WorktreeId>,
    /// The home's new changes to announce to each replica, but the one
    /// that sent them.
    announcements: Vec<(WorktreeId, Option<MemberId>)>,
}

impl Syncing {
    async fn hold(&self, worktree: &WorktreeId) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut worktrees = (self.worktrees.lock()).unwrap_or_else(PoisonError::into_inner);
            worktrees.entry(worktree.clone()).or_default().clone()
        };
        lock.lock_owned().await
    }

    pub(crate) fn want(&self, worktree: &WorktreeId) {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.syncs.insert(worktree.clone());
        self.nudged.notify_one();
    }

    fn announce(&self, worktree: &WorktreeId, except: Option<&MemberId>) {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        (wanted.announcements).push((worktree.clone(), except.cloned()));
        self.nudged.notify_one();
    }

    fn listen(&self, worktree: &WorktreeId) -> Listening {
        let listener = Arc::new(Listener::default());
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let listening = listeners.entry(worktree.clone()).or_default();
        listening.retain(|listener| listener.strong_count() > 0);
        listening.push(Arc::downgrade(&listener));
        Listening(listener)
    }

    fn report_set_aside(&self, worktree: &WorktreeId, saves: &files::Contents) {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(listening) = listeners.get_mut(worktree) else {
            return;
        };
        listening.retain(|listener| listener.strong_count() > 0);
        for listener in listening.iter().filter_map(Weak::upgrade) {
            let mut set_aside = listener.lock().unwrap_or_else(PoisonError::into_inner);
            set_aside.extend(
                saves
                    .iter()
                    .map(|(file, content)| (file.clone(), content.clone())),
            );
        }
    }

    fn take(&self) -> Wanted {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *wanted)
    }
}

async fn this_machine(daemon: &dyn crate::daemon::Daemon) -> Result<MemberId> {
    let this = (daemon.machines().this_machine().await?)
        .context("this machine is in no hub, so its worktrees have no replicas")?;
    Ok(this.id)
}

impl crate::Spaces {
    /// The home of the replica `worktree` here has changes it lacks.
    pub fn home_changed(&self, worktree: &WorktreeId) {
        self.syncing.want(worktree);
    }
}

/// A copy of a worktree on this machine that syncs with others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncedCopy {
    pub(crate) worktree: WorktreeId,
    pub(crate) path: PathBuf,
    pub(crate) copy: Copy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Copy {
    /// The home of a worktree another machine has a replica of.
    Home,
    Replica {
        home: MemberId,
    },
}

/// The ready copies here that sync: each home another machine has a
/// replica of, and each replica.
pub(crate) fn synced_copies(state: &State) -> Vec<SyncedCopy> {
    let ready = (shoal_store::spaces::workspace_rows(state))
        .filter(|row| row.state == WorkspaceState::Ready);
    ready
        .filter_map(|row| {
            let copy = match replicas::replica(state, &row.id) {
                Some(replica) => Copy::Replica { home: replica.home },
                None if !replicas::machines_with(state, &row.id).is_empty() => Copy::Home,
                None => return None,
            };
            Some(SyncedCopy {
                worktree: row.id.clone(),
                path: row.path.clone(),
                copy,
            })
        })
        .collect()
}

pub(crate) fn synced_copy(state: &State, worktree: &WorktreeId) -> Result<SyncedCopy> {
    let row = shoal_store::spaces::worktree_row(state, worktree)
        .with_context(|| format!("worktree {worktree} is not on this machine"))?;
    let copy = match replicas::copy_of(state, worktree) {
        WorktreeCopy::Home => Copy::Home,
        WorktreeCopy::Replica => {
            let replica = replicas::replica(state, worktree).context("the replica went")?;
            Copy::Replica { home: replica.home }
        }
    };
    Ok(SyncedCopy {
        worktree: worktree.clone(),
        path: row.path.clone(),
        copy,
    })
}

#[cfg(test)]
mod tests;
