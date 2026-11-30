//! What the keep-awake loop holds of the platform's inhibitor, and how it
//! changes to what the loop wants.
use std::sync::Arc;

use shoal_core::config::Config;
use shoal_daemon_base::alerts::AlertKind;

use super::{Lock, inhibitor::Inhibitor};
use crate::{daemon::Daemon, log};

pub(super) enum Hold {
    Released,
    Held(Box<Inhibitor>, Lock),
    /// The lock could not start or ended on its own under this config. It
    /// is retried once another lock is wanted or another config is in
    /// effect, since a reload may fix what failed.
    Failed(Arc<Config>, Lock),
}

impl Hold {
    /// Wait for a held inhibitor to end on its own.
    pub(super) async fn ended(&mut self) -> anyhow::Error {
        match self {
            Self::Held(inhibitor, _) => inhibitor.ended().await,
            Self::Released | Self::Failed(..) => std::future::pending().await,
        }
    }

    /// Release what it holds, once its process has exited.
    async fn release(self) {
        if let Self::Held(inhibitor, _) = self {
            inhibitor.end().await;
        }
    }
}

/// Change `hold` to the lock `wanted`, starting nothing while the machine
/// goes to sleep, since the platform refuses a blocking lock then. A new
/// lock starts before the one it replaces ends, so the platform never goes
/// unheld between them.
pub(super) async fn update(
    daemon: &dyn Daemon,
    hold: Hold,
    (wanted, asleep): (Lock, bool),
    config: &Arc<Config>,
    inhibitor: fn(Lock) -> &'static [&'static str],
) -> Hold {
    match hold {
        Hold::Held(held, lock) if lock == wanted => Hold::Held(held, lock),
        Hold::Failed(failed, lock) if lock == wanted && Arc::ptr_eq(&failed, config) => {
            Hold::Failed(failed, lock)
        }
        hold if wanted == Lock::None => {
            hold.release().await;
            Hold::Released
        }
        hold if asleep => hold,
        hold => {
            let started = Inhibitor::start(inhibitor(wanted)).await;
            hold.release().await;
            match started {
                Ok(started) => Hold::Held(Box::new(started), wanted),
                Err(error) => failed(daemon, error, (config.clone(), wanted)).await,
            }
        }
    }
}

/// What `hold` becomes once its inhibitor ended on its own with `error`:
/// failed under `config`, or released while the machine goes to sleep,
/// which may have ended it, so that it starts again once the machine woke.
pub(super) async fn lost(
    daemon: &dyn Daemon,
    (hold, error): (Hold, anyhow::Error),
    config: Arc<Config>,
    asleep: bool,
) -> Hold {
    let Hold::Held(_, lock) = hold else {
        return hold;
    };
    if asleep {
        log!("keep awake: as the machine goes to sleep: {error:#}");
        return Hold::Released;
    }
    failed(daemon, error, (config, lock)).await
}

async fn failed(
    daemon: &dyn Daemon,
    error: anyhow::Error,
    (config, lock): (Arc<Config>, Lock),
) -> Hold {
    let message = format!("Shoal could not keep this machine awake: {error:#}");
    log!("keep awake: {error:#}");
    daemon
        .alerts()
        .notify(None, AlertKind::KeepAwakeFailed, message)
        .await;
    Hold::Failed(config, lock)
}

#[cfg(test)]
mod tests;
