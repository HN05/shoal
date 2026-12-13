//! What the keep-awake loop holds of the platform's inhibitor, and how it
//! changes to what the loop wants.
use std::sync::Arc;

use shoal_core::config::Config;
use shoal_daemon_base::alerts::AlertKind;

use super::{Lock, inhibitor::Inhibitor};
use crate::follow_ups::FollowUps;
use crate::{daemon::Daemon, log};

#[derive(Default)]
pub(super) struct Hold {
    held: Option<(Box<Inhibitor>, Lock)>,
    /// A lock that could not start, or ended on its own, under this config.
    /// It is retried once another lock is wanted or another config is in
    /// effect, since a reload may fix what failed.
    failed: Option<(Arc<Config>, Lock)>,
}

impl Hold {
    /// The lock it holds.
    pub(super) fn lock(&self) -> Lock {
        self.held.as_ref().map_or(Lock::None, |(_, lock)| *lock)
    }

    /// Wait for a held inhibitor to end on its own.
    pub(super) async fn ended(&mut self) -> anyhow::Error {
        match &mut self.held {
            Some((inhibitor, _)) => inhibitor.ended().await,
            None => std::future::pending().await,
        }
    }

    /// Whether `lock` failed under `config`, so it waits for a change.
    fn failed(&self, lock: Lock, config: &Arc<Config>) -> bool {
        (self.failed.as_ref()).is_some_and(|(failed, failed_lock)| {
            *failed_lock == lock && Arc::ptr_eq(failed, config)
        })
    }

    /// Hold `started` as `lock`, releasing what it held once `started`
    /// holds, so the platform never goes unheld between them.
    async fn replace(self, started: Inhibitor, lock: Lock) -> Self {
        self.release().await;
        Self {
            held: Some((Box::new(started), lock)),
            failed: None,
        }
    }

    /// Release what it holds, once its process has exited.
    async fn release(self) {
        if let Some((inhibitor, _)) = self.held {
            inhibitor.end().await;
        }
    }
}

/// Change `hold` to the lock `wanted`, starting nothing while the machine
/// goes to sleep, since the platform refuses a blocking lock then. A lock
/// that fails to start leaves the one held, which still holds off what it
/// can.
pub(super) async fn update(
    agents: &crate::Agents,
    daemon: &dyn Daemon,
    hold: Hold,
    (wanted, asleep): (Lock, bool),
    config: &Arc<Config>,
    inhibitor: fn(Lock) -> &'static [&'static str],
) -> Hold {
    if wanted == Lock::None {
        hold.release().await;
        return Hold::default();
    }
    if hold.lock() == wanted {
        // A lock that failed to replace this one is retried once wanted again.
        return Hold {
            failed: None,
            ..hold
        };
    }
    if asleep || hold.failed(wanted, config) {
        return hold;
    }
    match Inhibitor::start(inhibitor(wanted)).await {
        Ok(started) => hold.replace(started, wanted).await,
        Err(error) => Hold {
            failed: Some(failed(agents, daemon, error, (config.clone(), wanted)).await),
            ..hold
        },
    }
}

/// What `hold` becomes once its inhibitor ended on its own with `error`:
/// failed under `config`, or released while the machine goes to sleep,
/// which may have ended it, so that it starts again once the machine woke.
pub(super) async fn lost(
    agents: &crate::Agents,
    daemon: &dyn Daemon,
    (hold, error): (Hold, anyhow::Error),
    config: Arc<Config>,
    asleep: bool,
) -> Hold {
    let lock = hold.lock();
    if asleep {
        log!("keep awake: as the machine goes to sleep: {error:#}");
        return Hold::default();
    }
    Hold {
        held: None,
        failed: Some(failed(agents, daemon, error, (config, lock)).await),
    }
}

/// Tell the user that `lock` failed under `config`, and record it.
async fn failed(
    agents: &crate::Agents,
    daemon: &dyn Daemon,
    error: anyhow::Error,
    (config, lock): (Arc<Config>, Lock),
) -> (Arc<Config>, Lock) {
    let message = format!("Shoal could not keep this machine awake: {error:#}");
    log!("keep awake: {error:#}");
    agents
        .follow_up(
            daemon,
            FollowUps::notify(None, AlertKind::KeepAwakeFailed, message),
        )
        .await;
    (config, lock)
}

#[cfg(test)]
mod tests;
