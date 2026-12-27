//! The settings the daemon reads from the global, shared and repository
//! config files. A read of settings reads the layers the workspace
//! `workspace` names reads, else those of the registered repository
//! `repository` names, else the global and shared config alone with
//! `global`. Without any, it reads those of the space or checkout the
//! client runs in, else the global and shared config.
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{config, connection::Daemon};
use shoal_protocol::{
    agent::Agent,
    config::{
        answers::{AgentAbilities, CommandDefinition, ConfigReport, NamedCommand, ReloadReport},
        check::ConfigFiles,
    },
    protocol::{ConfigTarget, ErrorCode, ItemContext},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Each setting, with the layer and file it comes from.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub global: bool,
}

impl Declaration for Show {
    const NAME: &'static str = "shoal/config/show";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::report");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ConfigReport;
}

impl Method for Show {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ConfigReport> {
        let target = target(context, self.workspace, self.repository, self.global).await?;
        config::report(&context.daemon, target).await
    }
}

/// The layers a read of settings reads.
async fn target<D: Daemon>(
    context: &Context<D>,
    workspace: Option<SpaceSelector>,
    repository: Option<String>,
    global: bool,
) -> anyhow::Result<ConfigTarget> {
    match (workspace, repository, global) {
        (Some(workspace), None, false) => Ok(ConfigTarget::Space(
            current::space(context, workspace).await?,
        )),
        (None, Some(named), false) => Ok(ConfigTarget::Repository(
            current::repository_selector(context, &named).await?,
        )),
        (None, None, true) => Ok(ConfigTarget::Global),
        (None, None, false) => here(context).await,
        _ => Err(current::invalid(
            "name one of workspace, repository and global, not several".to_owned(),
        )),
    }
}

/// The layers of the space the client runs in, else of the checkout,
/// else the global ones.
async fn here<D: Daemon>(context: &Context<D>) -> anyhow::Result<ConfigTarget> {
    if let Some(space) = current::here(context).await? {
        return Ok(ConfigTarget::Space(space));
    }
    Ok(match current::checkout_here(context).await? {
        Some(ItemContext::Checkout(repository)) => ConfigTarget::Repository(repository.into()),
        Some(ItemContext::Space { space, .. }) => ConfigTarget::Space(space),
        None => ConfigTarget::Global,
    })
}

/// Have the daemon read the global and shared config files again, with
/// what it found wrong in them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reload {}

impl Declaration for Reload {
    const NAME: &'static str = "shoal/config/reload";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::reload");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ReloadReport;
}

impl Method for Reload {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ReloadReport> {
        (config::reload(&context.daemon).await?).context("the daemon stopped answering")
    }
}

/// Each command `shoal run` runs by name, with the layer that defines it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Commands {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub global: bool,
}

impl Declaration for Commands {
    const NAME: &'static str = "shoal/config/commands";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::commands");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<CommandDefinition>;
}

impl Method for Commands {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<CommandDefinition>> {
        let target = target(context, self.workspace, self.repository, self.global).await?;
        config::commands(&context.daemon, target).await
    }
}

/// What `shoal run` runs by the name `name`: a configured command's
/// arguments, `agent` for the name of an agent, else `unknown`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub global: bool,
}

impl Declaration for Command {
    const NAME: &'static str = "shoal/config/command";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::named_command");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = NamedCommand;
}

impl Method for Command {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<NamedCommand> {
        let target = target(context, self.workspace, self.repository, self.global).await?;
        config::named_command(&context.daemon, target, self.name).await
    }
}

/// Where the repository layers' files are: the committed file's worktree
/// or checkout and the local config's repository directory.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Files {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub global: bool,
}

impl Declaration for Files {
    const NAME: &'static str = "shoal/config/files";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::files");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ConfigFiles;
}

impl Method for Files {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ConfigFiles> {
        let target = target(context, self.workspace, self.repository, self.global).await?;
        config::files(&context.daemon, target).await
    }
}

/// The agents whose command the client's `PATH` finds, as the settings
/// configure them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstalledAgents {
    #[serde(default)]
    pub workspace: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub global: bool,
}

impl Declaration for InstalledAgents {
    const NAME: &'static str = "shoal/config/installed_agents";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::installed_agents");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Agent>;
}

impl Method for InstalledAgents {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Agent>> {
        let target = target(context, self.workspace, self.repository, self.global).await?;
        let search_path = context.env().get("PATH").map_or("", String::as_str);
        config::installed_agents(&context.daemon, target, search_path.as_ref()).await
    }
}

/// Whether the agent `agent` forks its session and the key that
/// interrupts it, as the space `space`, else the caller's own, configures
/// it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Abilities {
    pub agent: Agent,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Abilities {
    const NAME: &'static str = "shoal/config/agent_abilities";
    const CLIENT: Option<&'static str> = Some("shoal_client::config::agent_abilities");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("agent");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = AgentAbilities;
}

impl Method for Abilities {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<AgentAbilities> {
        let space = current::own_space(context, self.space).await?;
        config::agent_abilities(&context.daemon, space, self.agent).await
    }
}
