//! The demos a workspace runs for the user to try: those its config
//! names and those running, whose terminal screens a client reads and
//! types into. Each acts in the workspace `space`, else the caller's own.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{config, connection::Daemon, demos};
use shoal_protocol::{
    demos::{Demo, DemoUse, Overrides, Preset, Running, Scheme, Screen, Start},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

use super::leases;

const ERRORS: &[ErrorCode] = &[ErrorCode::ScopeDenied];

/// The running demos of the workspace `space`, else of the client's, else
/// of every workspace.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/demos/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::demos::running");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Running>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Running>> {
        let space = match current::optional_space(context, self.space).await? {
            Some(space) => Some(space),
            None => current::here(context).await?,
        };
        demos::running(&context.daemon, space, DemoUse::Watch).await
    }
}

/// The demos the workspace's config names, by name.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Configured {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Configured {
    const NAME: &'static str = "shoal/demos/configured";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::demos");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = BTreeMap<String, Demo>;
}

impl Method for Configured {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<BTreeMap<String, Demo>> {
        let space = current::own_space(context, self.space).await?;
        config::demos(&context.daemon, space).await
    }
}

/// Start the configured demo `name`, or `command` as the demo `name`, in
/// place of the running demo of that name. Without a name, the only
/// configured demo starts, or `command` as `demo`. `preset`, `scheme`,
/// `opener` and `ports` replace what the config sets. A start that waits
/// for a simulator fails with `busy`, unless `queue` keeps its place, and
/// one that waits for approval with `approval_pending`. A terminal demo
/// opens where `terminal.default_host` names.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartDemo {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub preset: Option<Preset>,
    #[serde(default)]
    pub scheme: Option<Scheme>,
    #[serde(default)]
    pub opener: Option<String>,
    #[serde(default)]
    pub ports: Vec<String>,
    #[serde(default)]
    pub queue: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for StartDemo {
    const NAME: &'static str = "shoal/demos/start";
    const CLIENT: Option<&'static str> = Some("shoal_client::demos::start");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Running;
}

impl Method for StartDemo {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Running> {
        let overrides = Overrides {
            preset: self.preset,
            scheme: self.scheme,
            opener: self.opener,
            ports: self.ports,
        };
        overrides
            .validate()
            .map_err(|error| current::invalid(format!("{error:#}")))?;
        let space = current::own_space(context, self.space).await?;
        let start = Start {
            name: self.name,
            command: self.command,
            overrides,
            queue: self.queue,
            launch: uuid::Uuid::new_v4().to_string(),
            env: None,
        };
        let started = demos::start(&context.daemon, space, start).await?;
        leases::acquired(started).map(|running| *running)
    }
}

/// The last `lines` lines of the terminal screen of the running demo
/// `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadScreen {
    pub name: String,
    #[serde(default = "screen_lines")]
    pub lines: usize,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

fn screen_lines() -> usize {
    50
}

impl Declaration for ReadScreen {
    const NAME: &'static str = "shoal/demos/screen";
    const CLIENT: Option<&'static str> = Some("shoal_client::demos::screen");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Screen;
}

impl Method for ReadScreen {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Screen> {
        let space = current::own_space(context, self.space).await?;
        let reading = demos::screen(space, self.name, self.lines);
        reading.send(&context.daemon).await
    }
}

/// Type `keys` into the terminal of the running demo `name`, as
/// `shoal demo send` takes them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SendKeys {
    pub name: String,
    pub keys: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for SendKeys {
    const NAME: &'static str = "shoal/demos/send_keys";
    const CLIENT: Option<&'static str> = Some("shoal_client::demos::send_keys");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for SendKeys {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        let sending = demos::send_keys(space, self.name, self.keys);
        sending.send(&context.daemon).await
    }
}

/// Stop the running demo `name`, or every running demo without one.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Stop {
    const NAME: &'static str = "shoal/demos/stop";
    const CLIENT: Option<&'static str> = Some("shoal_client::demos::stop");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for Stop {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        demos::stop(&context.daemon, space, self.name).await
    }
}
