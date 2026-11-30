//! Quay's native runtime: it runs the core's daemon effects with tokio and
//! `shoal-client` against the local daemon's socket, as the user, and
//! reports each result as a message. The terminal client, the Linux app and
//! the Apple apps' bindings run the core through it.
mod app;
mod reading;
mod subscribing;
mod writing;

use quay_core::{
    Msg,
    effects::{DaemonEffect, Effect, ShellEffect},
};
use shoal_client::connection::Connector;
use tokio::{sync::mpsc, task::AbortHandle};

pub use app::App;

/// What runs the core's daemon effects, each in a task of its own.
pub struct Runtime {
    connector: Connector,
    messages: mpsc::UnboundedSender<Msg>,
    /// The running subscription, which a new one replaces.
    subscription: Option<AbortHandle>,
}

impl Runtime {
    /// A runtime against `connector`'s daemon, with the receiver of the
    /// messages its effects report. It spawns onto the current tokio
    /// runtime.
    pub fn new(connector: Connector) -> (Self, mpsc::UnboundedReceiver<Msg>) {
        let (messages, received) = mpsc::unbounded_channel();
        let runtime = Self {
            connector,
            messages,
            subscription: None,
        };
        (runtime, received)
    }

    /// Run `effect`, or return it when the shell runs it.
    pub fn run(&mut self, effect: Effect) -> Option<ShellEffect> {
        match effect {
            Effect::Daemon(effect) => {
                self.run_daemon(effect);
                None
            }
            Effect::Shell(effect) => Some(effect),
        }
    }

    fn run_daemon(&mut self, effect: DaemonEffect) {
        let connector = self.connector.clone();
        let messages = self.messages.clone();
        match effect {
            DaemonEffect::Subscribe { topics } => {
                let task = tokio::spawn(subscribing::follow(connector, topics, messages));
                if let Some(previous) = self.subscription.replace(task.abort_handle()) {
                    previous.abort();
                }
            }
            DaemonEffect::Write { id, write } => {
                tokio::spawn(async move {
                    let _ = messages.send(writing::send(&connector, id, write).await);
                });
            }
            DaemonEffect::LoadDiff { space } => {
                tokio::spawn(async move {
                    let result = reading::diff(&connector, &space).await;
                    let _ = messages.send(Msg::DiffLoaded { space, result });
                });
            }
            DaemonEffect::LoadFiles { space } => {
                tokio::spawn(async move {
                    let result = reading::files(&connector, &space).await;
                    let _ = messages.send(Msg::FilesLoaded { space, result });
                });
            }
            DaemonEffect::LoadDemos { space } => {
                tokio::spawn(async move {
                    let result = reading::demos(&connector, &space).await;
                    let _ = messages.send(Msg::DemosLoaded { space, result });
                });
            }
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(subscription) = self.subscription.take() {
            subscription.abort();
        }
    }
}

/// The text of `error` with its causes, as the core shows a reason.
fn reason(error: &anyhow::Error) -> String {
    format!("{error:#}")
}

#[cfg(test)]
mod tests;
