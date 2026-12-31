//! The loop that syncs this machine's copies: a save, an announcement of
//! the home or a periodic catch-up starts a round.
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::protocol::{Body, Operation, SpaceMethod};
use tokio::task::JoinSet;

use super::watching::{Changes, Noted, Watchers};
use super::{Copy, synced_copies, synced_copy};
use crate::daemon::Daemon;
use crate::replicas::records as replicas;

/// How often a replica asks its home for changes it was not told of, as
/// when the home was offline.
const CATCH_UP: Duration = Duration::from_secs(30);

/// Saves in a burst take one round.
const SETTLE: Duration = Duration::from_millis(200);

pub async fn run(daemon: Arc<dyn Daemon>) {
    let changes = Arc::new(Changes::default());
    let mut watchers = Watchers::new(changes.clone());
    let mut rounds = Rounds::default();
    rounds.others.spawn(take_saves(daemon.clone(), changes));
    let mut catch_up = tokio::time::interval(CATCH_UP);
    let (mut copies, mut followed) = (Vec::new(), None);
    loop {
        let spaces = daemon.spaces();
        let state = spaces.store.state();
        if followed != Some(state.sequence()) {
            copies = synced_copies(&state);
            watchers.follow(&copies);
            followed = Some(state.sequence());
        }
        let wanted = spaces.syncing.take();
        for (worktree, except) in wanted.announcements {
            let daemon = daemon.clone();
            rounds
                .others
                .spawn(async move { announce(&*daemon, &worktree, except).await });
        }
        for worktree in wanted.syncs {
            rounds.start(&daemon, worktree);
        }
        tokio::select! {
            () = spaces.syncing.nudged.notified() => {}
            _ = catch_up.tick() => {
                let replicas = copies.iter().filter(|copy| matches!(copy.copy, Copy::Replica { .. }));
                for copy in replicas {
                    spaces.syncing.want(&copy.worktree);
                }
            }
            Some(ended) = rounds.syncs.join_next() => {
                if let Ok(worktree) = ended {
                    rounds.end(&daemon, worktree);
                }
            }
            Some(_) = rounds.others.join_next() => {}
        }
    }
}

/// Asks for a round of each copy whose watcher noted a change it syncs,
/// once a burst of changes settles.
async fn take_saves(daemon: Arc<dyn Daemon>, changes: Arc<Changes>) {
    loop {
        changes.noticed().await;
        tokio::time::sleep(SETTLE).await;
        for (worktree, noted) in changes.take() {
            match syncs_any(&*daemon, &worktree, noted).await {
                Ok(false) => {}
                Ok(true) => daemon.spaces().syncing.want(&worktree),
                Err(error) => {
                    crate::log!("changes of worktree {worktree} were not filtered: {error:#}");
                    daemon.spaces().syncing.want(&worktree);
                }
            }
        }
    }
}

async fn syncs_any(daemon: &dyn Daemon, worktree: &WorktreeId, noted: Noted) -> Result<bool> {
    let Noted::Paths(paths) = noted else {
        return Ok(true);
    };
    let copy = synced_copy(&daemon.spaces().store.state(), worktree)?;
    let syncable = crate::git::synced_files::syncable(&copy.path, paths.into_iter().collect());
    Ok(!syncable.await?.is_empty())
}

/// One round of each worktree runs at a time. Another wanted meanwhile
/// runs once it ends.
#[derive(Default)]
struct Rounds {
    syncs: JoinSet<WorktreeId>,
    running: BTreeSet<WorktreeId>,
    again: BTreeSet<WorktreeId>,
    others: JoinSet<()>,
}

impl Rounds {
    fn start(&mut self, daemon: &Arc<dyn Daemon>, worktree: WorktreeId) {
        if !self.running.insert(worktree.clone()) {
            self.again.insert(worktree);
            return;
        }
        let daemon = daemon.clone();
        self.syncs.spawn(async move {
            tokio::time::sleep(SETTLE).await;
            if let Err(error) = sync(&*daemon, &worktree).await {
                crate::log!("worktree {worktree} did not sync: {error:#}");
            }
            worktree
        });
    }

    fn end(&mut self, daemon: &Arc<dyn Daemon>, worktree: WorktreeId) {
        self.running.remove(&worktree);
        if self.again.remove(&worktree) {
            self.start(daemon, worktree);
        }
    }
}

async fn sync(daemon: &dyn Daemon, worktree: &WorktreeId) -> Result<()> {
    let spaces = daemon.spaces();
    let copy = synced_copy(&spaces.store.state(), worktree)?;
    match &copy.copy {
        Copy::Home => {
            let _syncing = spaces.syncing.hold(worktree).await;
            if spaces.order_own_saves(worktree, &copy.path).await?.advanced {
                spaces.syncing.announce(worktree, None);
            }
        }
        Copy::Replica { home } => {
            spaces
                .sync_replica(daemon, worktree, (&copy.path, home))
                .await?;
        }
    }
    Ok(())
}

/// Tells each machine with a replica of `worktree` but `except` that its
/// home has new changes. One that misses it catches up later.
async fn announce(daemon: &dyn Daemon, worktree: &WorktreeId, except: Option<MemberId>) {
    let machines = replicas::machines_with(&daemon.spaces().store.state(), worktree);
    for machine in machines
        .iter()
        .filter(|machine| Some(*machine) != except.as_ref())
    {
        if let Err(error) = tell_changed(daemon, worktree, machine).await {
            crate::log!("machine {machine} was not told worktree {worktree} changed: {error:#}");
        }
    }
}

async fn tell_changed(
    daemon: &dyn Daemon,
    worktree: &WorktreeId,
    machine: &MemberId,
) -> Result<()> {
    let member = crate::replicas::joined_machine(daemon, machine).await?;
    let changed = SpaceMethod::WorktreeChanged {
        worktree: worktree.clone(),
    };
    let told = daemon
        .relay()
        .ask_machine(&member, Operation::Space(changed), Caller::root());
    match told.await? {
        Body::Ok => Ok(()),
        body => Err(body.unexpected("Ok")),
    }
}
