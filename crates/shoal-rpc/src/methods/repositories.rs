//! The repositories Shoal registers. A method acts on the registered
//! repository `repository` names, by its selector such as `r3`, its name or
//! its path in the client's working directory; without one, on the
//! repository the client runs in.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, output::repositories::LocalConfig, repositories};
use shoal_protocol::{
    config::edit::Change,
    hub::repository_listing::RepositoryListing,
    model::{CheckoutSync, LocalConfigEdit, Repository, SyncedRepository, WorktreeRepository},
    protocol::ErrorCode,
    repository::Selector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::ScopeDenied];

/// The registered repository `named` names, else the one the client runs
/// in.
async fn selected<D: Daemon>(
    context: &Context<D>,
    named: Option<String>,
) -> anyhow::Result<Selector> {
    let named = named.unwrap_or_else(|| "r.".to_owned());
    current::repository_selector(context, &named).await
}

/// The repositories this machine registers and, with their machines, those
/// the network's other machines register.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {}

impl Declaration for List {
    const NAME: &'static str = "shoal/repositories/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::listing");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RepositoryListing;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RepositoryListing> {
        repositories::listing(&context.daemon).await
    }
}

/// Register the repository `source`, a checkout's path or a URL to clone,
/// as `name`; a URL clones into `path` instead of `root_dir`. A `shared`
/// one the network's other machines register and clone too.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub source: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub shared: bool,
}

impl Declaration for Add {
    const NAME: &'static str = "shoal/repositories/add";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::register");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("source");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Repository;
}

impl Method for Add {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Repository> {
        let source = current::repository_selector(context, &self.source).await?;
        let path = (self.path)
            .map(|path| files::local(context.directory(), path))
            .transpose()?;
        repositories::register(&context.daemon, source, self.name, path, self.shared).await
    }
}

/// Rename a registered repository to `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    pub name: String,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Rename {
    const NAME: &'static str = "shoal/repositories/rename";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::rename");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Repository;
}

impl Method for Rename {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Repository> {
        let repository = selected(context, self.repository).await?;
        repositories::rename(&context.daemon, repository, self.name).await
    }
}

/// Share a registered repository with the network's other machines, which
/// register and clone it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Share {
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Share {
    const NAME: &'static str = "shoal/repositories/share";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::share");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Repository;
}

impl Method for Share {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Repository> {
        let repository = selected(context, self.repository).await?;
        repositories::share(&context.daemon, repository, true).await
    }
}

/// Stop sharing a registered repository; the other machines keep theirs.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unshare {
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Unshare {
    const NAME: &'static str = "shoal/repositories/unshare";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::share");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Repository;
}

impl Method for Unshare {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Repository> {
        let repository = selected(context, self.repository).await?;
        repositories::share(&context.daemon, repository, false).await
    }
}

/// Fetch a registered repository and bring its checkout's default branch
/// up to date.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncRepository {
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for SyncRepository {
    const NAME: &'static str = "shoal/repositories/sync";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::sync");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SyncedRepository;
}

impl Method for SyncRepository {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SyncedRepository> {
        let repository = selected(context, self.repository).await?;
        repositories::sync(&context.daemon, repository).await
    }
}

/// A registered repository's local config file, with its text unless no
/// file exists yet.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Config {
    const NAME: &'static str = "shoal/repositories/config";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::local_config");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = LocalConfig;
}

impl Method for Config {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<LocalConfig> {
        let repository = selected(context, self.repository).await?;
        repositories::local_config(&context.daemon, repository).await
    }
}

/// Set each key of `changes` in a registered repository's local config to
/// its value, TOML or an unquoted string, or remove it without one; with
/// `shared`, in the repository's settings the network's machines share.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditConfig {
    pub changes: Vec<Change>,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for EditConfig {
    const NAME: &'static str = "shoal/repositories/edit_config";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::edit_local_config");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("changes");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = LocalConfigEdit;
}

impl Method for EditConfig {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<LocalConfigEdit> {
        let repository = selected(context, self.repository).await?;
        let changes = self.changes;
        repositories::edit_local_config(&context.daemon, repository, self.shared, changes).await
    }
}

/// The registered repositories whose checkout's last sync failed, since
/// when and why.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FailingSyncs {}

impl Declaration for FailingSyncs {
    const NAME: &'static str = "shoal/repositories/failing_syncs";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::failing_syncs");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<CheckoutSync>;
}

impl Method for FailingSyncs {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<CheckoutSync>> {
        repositories::failing_syncs(&context.daemon).await
    }
}

/// The registered repository a worktree outside Shoal at `path`, absolute
/// or in the client's working directory, belongs to, else those it may.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorktreeOwner {
    pub path: PathBuf,
}

impl Declaration for WorktreeOwner {
    const NAME: &'static str = "shoal/repositories/worktree_owner";
    const CLIENT: Option<&'static str> = Some("shoal_client::repositories::worktree_repository");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("path");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = WorktreeRepository;
}

impl Method for WorktreeOwner {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<WorktreeRepository> {
        let path = files::local(context.directory(), self.path)?;
        repositories::worktree_repository(&context.daemon, path).await
    }
}
