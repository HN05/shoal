//! What the keep-awake loop holds of the platform's inhibitor, and how it
//! changes to what the loop wants.
use std::sync::Arc;

use shoal_core::config::Config;
use shoal_daemon_base::alerts::AlertKind;

use super::inhibitor::Inhibitor;
use crate::{daemon::Daemon, log};

pub(super) enum Hold {
    Released,
    Held(Box<Inhibitor>),
    /// The inhibitor could not start or ended on its own under this config.
    /// It is retried once agents run out of work or another config is in
    /// effect, since a reload may fix what failed.
    Failed(Arc<Config>),
}

impl Hold {
    /// Wait for a held inhibitor to end on its own.
    pub(super) async fn ended(&mut self) -> anyhow::Error {
        match self {
            Self::Held(inhibitor) => inhibitor.ended().await,
            Self::Released | Self::Failed(_) => std::future::pending().await,
        }
    }
}

/// Change `hold` to what is `wanted`, starting nothing while the machine goes
/// to sleep, since the platform refuses a blocking lock then.
pub(super) async fn update(
    daemon: &dyn Daemon,
    hold: Hold,
    (wanted, asleep): (bool, bool),
    config: &Arc<Config>,
    inhibitor: &[&str],
) -> Hold {
    match (hold, wanted) {
        (hold @ (Hold::Released | Hold::Failed(_)), true) if asleep => hold,
        (Hold::Failed(failed), true) if Arc::ptr_eq(&failed, config) => Hold::Failed(failed),
        (Hold::Released | Hold::Failed(_), true) => match Inhibitor::start(inhibitor) {
            Ok(inhibitor) => Hold::Held(Box::new(inhibitor)),
            Err(error) => failed(daemon, error, config.clone()).await,
        },
        (hold @ Hold::Held(_), true) => hold,
        (Hold::Held(inhibitor), false) => {
            inhibitor.end().await;
            Hold::Released
        }
        (_, false) => Hold::Released,
    }
}

/// The hold once its inhibitor ended on its own with `error`: failed under
/// `config`, or released while the machine goes to sleep, which may have
/// ended it, so that it starts again once the machine woke.
pub(super) async fn lost(
    daemon: &dyn Daemon,
    error: anyhow::Error,
    config: Arc<Config>,
    asleep: bool,
) -> Hold {
    if asleep {
        log!("keep awake: as the machine goes to sleep: {error:#}");
        return Hold::Released;
    }
    failed(daemon, error, config).await
}

async fn failed(daemon: &dyn Daemon, error: anyhow::Error, config: Arc<Config>) -> Hold {
    let message = format!("Shoal could not keep this machine awake: {error:#}");
    log!("keep awake: {error:#}");
    daemon
        .alerts()
        .notify(None, AlertKind::KeepAwakeFailed, message)
        .await;
    Hold::Failed(config)
}

#[cfg(test)]
mod tests;
