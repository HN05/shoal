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

pub(super) async fn update(
    daemon: &dyn Daemon,
    hold: Hold,
    wanted: bool,
    config: &Arc<Config>,
    inhibitor: &[&str],
) -> Hold {
    match (hold, wanted) {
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

pub(super) async fn failed(daemon: &dyn Daemon, error: anyhow::Error, config: Arc<Config>) -> Hold {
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
