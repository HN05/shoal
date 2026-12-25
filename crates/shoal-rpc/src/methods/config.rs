//! The settings the daemon reads from the global, shared and repository
//! config files.
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{config, connection::Daemon};
use shoal_protocol::{
    config::answers::{ConfigReport, ReloadReport},
    protocol::{ConfigTarget, ErrorCode, ItemContext},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Each setting, with the layer and file it comes from, as the workspace
/// `workspace` names reads them, else the registered repository
/// `repository` names, else the global and shared config alone with
/// `global`. Without any, as the space or checkout the client runs in reads
/// them, else the global and shared config.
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

/// The layers `shoal/config/show` reads.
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
