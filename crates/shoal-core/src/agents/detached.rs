use crate::agent::Agent;
use std::{ffi::OsString, path::Path};

use anyhow::Result;
use futures_util::future::BoxFuture;

use crate::{agent::ModelChoice, config::Effective, paths::Paths};
use shoal_protocol::agents::Delivery;

pub trait App: Sync {
    fn name(&self) -> &'static str;

    fn agent(&self) -> Agent;

    /// What a workspace session's execution records as its agent.
    fn execution_agent(&self) -> Agent;

    /// Where its sessions run, for a user looking for one.
    fn place(&self) -> &'static str;

    /// Whether the agent takes the arguments it is configured with, such as
    /// its instructions apart from its first message and other working
    /// directories.
    fn takes_agent_args(&self) -> bool;

    fn not_inherited(&self) -> &'static [&'static str];

    fn prepare<'a>(&'a self, session: Session<'a>) -> BoxFuture<'a, Result<Box<dyn Prepared>>>;
}

pub struct Session<'a> {
    pub paths: &'a Paths,
    pub inherited: &'a crate::env::Environment,
    pub http: &'a shoal_http::LazyClient,
    pub directory: &'a Path,
    pub branch: Option<&'a str>,
    pub prompt: Option<String>,
    pub args: Vec<OsString>,
}

pub trait Prepared: Send + Sync {
    fn command(&self) -> Vec<OsString>;

    fn env(&self) -> Vec<(&'static str, String)>;

    /// Undo the preparation of a session that never started.
    fn discard(self: Box<Self>) -> BoxFuture<'static, ()>;

    /// Deliver the first message to the started session, failing when it
    /// does not arrive.
    fn deliver(&self) -> BoxFuture<'_, Result<Delivered>>;
}

pub struct Delivered {
    pub note: &'static str,
    pub fields: Delivery,
}

/// The arguments that run `app`'s agent, started as `name`, with `model`;
/// refused when the app passes the agent no arguments or the agent has no
/// template for a value `model` sets.
pub fn model_args(
    app: &dyn App,
    settings: &Effective,
    name: &Agent,
    model: &ModelChoice,
) -> Result<Vec<OsString>> {
    if model.is_empty() {
        return Ok(Vec::new());
    }
    anyhow::ensure!(
        app.takes_agent_args(),
        "cannot start {name} with a configured or requested model or effort: {} passes {} no \
         arguments",
        app.name(),
        app.agent()
    );
    super::model_args(settings, &app.agent(), model)
}
