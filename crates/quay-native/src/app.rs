//! A client's loop: the core's model, updated by what the user does and
//! what the runtime reports, with the runtime running its effects.
use std::time::Duration;

use quay_core::{Config, Model, Msg, effects::Effect, effects::ShellEffect};
use shoal_client::connection::Connector;
use shoal_protocol::time::UnixTime;
use tokio::{sync::mpsc, task::AbortHandle};

use crate::Runtime;

/// How often relative times, such as `5m`, are read again.
const TICK: Duration = Duration::from_secs(30);

/// A model that runs its daemon effects through a [`Runtime`] and hands
/// the shell the rest.
pub struct App {
    model: Model,
    runtime: Runtime,
    messages: mpsc::UnboundedReceiver<Msg>,
    ticker: AbortHandle,
}

impl App {
    /// Start a model against `connector`'s daemon, with the shell effects
    /// its start asks for. It spawns onto the current tokio runtime.
    pub fn start(connector: Connector, config: Config) -> (Self, Vec<ShellEffect>) {
        let (model, effects) = Model::new(config, UnixTime::now(), None);
        let (runtime, messages) = Runtime::new(connector);
        let ticker = tokio::spawn(tick(runtime.messages.clone())).abort_handle();
        let mut app = Self {
            model,
            runtime,
            messages,
            ticker,
        };
        let shell = app.run(effects);
        (app, shell)
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Apply what the user did, with the shell effects it asks for.
    pub fn send(&mut self, msg: Msg) -> Vec<ShellEffect> {
        let effects = self.model.update(msg);
        self.run(effects)
    }

    /// Wait for the runtime's next report and apply it, with the shell
    /// effects it asks for.
    pub async fn next(&mut self) -> Vec<ShellEffect> {
        match self.messages.recv().await {
            Some(msg) => self.send(msg),
            // The runtime keeps a sender, so the channel never closes.
            None => Vec::new(),
        }
    }

    fn run(&mut self, effects: Vec<Effect>) -> Vec<ShellEffect> {
        (effects.into_iter())
            .filter_map(|effect| self.runtime.run(effect))
            .collect()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.ticker.abort();
    }
}

/// Report the time every [`TICK`] until the receiver of `messages` goes.
async fn tick(messages: mpsc::UnboundedSender<Msg>) {
    let mut interval = tokio::time::interval(TICK);
    loop {
        interval.tick().await;
        if messages.send(Msg::Tick(UnixTime::now())).is_err() {
            return;
        }
    }
}
