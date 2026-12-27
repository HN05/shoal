//! Keeps every space's watches read while the daemon runs.
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use shoal_daemon_base::log;
use shoal_ids::space_ids::SpaceId;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until, timeout_at};

use crate::Watches;
use crate::daemon::Daemon;
use crate::records;

/// How many times as long as a look took the space rests before the next.
const REST: u32 = 4;

/// A burst of commits makes one look.
const APART: Duration = Duration::from_secs(2);

/// How long a space rests after a look that failed.
const AFTER_FAILURE: Duration = Duration::from_secs(30);

impl Watches {
    /// Read the watches of every space that is not done, each space on its
    /// own, now and after each commit, until the store closes.
    pub async fn keep<D: Daemon + 'static>(self: Arc<Self>, daemon: Arc<D>) {
        let mut commits = self.store.watch_log();
        let mut spaces = JoinSet::new();
        let mut kept: HashSet<SpaceId> = HashSet::new();
        loop {
            for owner in self.owners() {
                if kept.insert(owner.clone()) {
                    let (watches, daemon) = (self.clone(), daemon.clone());
                    spaces.spawn(async move {
                        watches.keep_space(daemon, &owner).await;
                        owner
                    });
                }
            }
            tokio::select! {
                changed = commits.changed() => if changed.is_err() { return },
                Some(ended) = spaces.join_next() => match ended {
                    Ok(owner) => {
                        kept.remove(&owner);
                    }
                    Err(error) => {
                        log!("a space's watches stopped being read: {error}");
                        return;
                    }
                },
            }
        }
    }

    /// Every space with something to look at.
    fn owners(&self) -> HashSet<SpaceId> {
        let state = self.store.state();
        (records::owners(&state).into_iter())
            .filter(|owner| !self.records.is_done(&state, owner))
            .collect()
    }

    async fn keep_space<D: Daemon>(&self, daemon: Arc<D>, owner: &SpaceId) {
        let mut commits = self.store.watch_log();
        loop {
            // A commit during the look makes the next.
            commits.borrow_and_update();
            let started = Instant::now();
            let looked = {
                let _operation = self.gates.background_pass().await;
                let look = self.look(&*daemon, owner);
                self.slow_record.pass("saved watches", look).await
            };
            let (earliest, latest) = match looked {
                Ok(None) => return,
                Ok(Some(pace)) => (
                    started + pace.apart.max(APART).max(started.elapsed() * REST),
                    started + pace.idle,
                ),
                Err(error) => {
                    log!("look at the watches of space {owner}: {error:#}");
                    (
                        Instant::now() + AFTER_FAILURE,
                        Instant::now() + AFTER_FAILURE,
                    )
                }
            };
            sleep_until(earliest).await;
            if let Ok(Err(_)) = timeout_at(latest, commits.changed()).await {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
