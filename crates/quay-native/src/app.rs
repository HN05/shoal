use std::{ffi::OsString, time::Duration};

use quay_core::{Config, Model, Msg, effects::Effect, effects::ShellEffect};
use shoal_client::connection::Connector;
use shoal_protocol::time::UnixTime;
use tokio::{sync::mpsc, task::AbortHandle};

use crate::Runtime;

const TICK: Duration = Duration::from_secs(30);

pub struct App {
    model: Model,
    runtime: Runtime,
    messages: mpsc::UnboundedReceiver<Msg>,
    ticker: AbortHandle,
}

impl App {
    /// Start against `connector`'s daemon, which looks for the agents a new
    /// thread may run on `search_path`.
    pub fn start(
        connector: Connector,
        config: Config,
        search_path: OsString,
    ) -> (Self, Vec<ShellEffect>) {
        let (model, effects) = Model::new(config, UnixTime::now(), None);
        let (runtime, messages) = Runtime::new(connector, search_path);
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

    pub fn send(&mut self, msg: Msg) -> Vec<ShellEffect> {
        let effects = self.model.update(msg);
        self.run(effects)
    }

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

async fn tick(messages: mpsc::UnboundedSender<Msg>) {
    let mut interval = tokio::time::interval(TICK);
    loop {
        interval.tick().await;
        if messages.send(Msg::Tick(UnixTime::now())).is_err() {
            return;
        }
    }
}
