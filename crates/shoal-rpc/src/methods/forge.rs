//! What a repository's forge supports and answers, each read where
//! [`current::repo_target`] finds from `space` and `repository`.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use shoal_client::{connection::Daemon, forge_reads, output::download::Written};
use shoal_protocol::{
    forge::{
        capability,
        items::reaction::allowed::AllowedReactions,
        raw::{HttpMethod, RawRequest},
    },
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    files,
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// What the repository's forge supports, such as merge methods, draft PRs
/// and search by meaning.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Capabilities {
    const NAME: &'static str = "shoal/forge/capabilities";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::capabilities");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = capability::Capabilities;
}

impl Method for Capabilities {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<capability::Capabilities> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        forge_reads::capabilities(&context.daemon, target).await
    }
}

/// The reactions the repository's forge accepts on each kind of post.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reactions {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Reactions {
    const NAME: &'static str = "shoal/forge/reactions";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::reactions");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = AllowedReactions;
}

impl Method for Reactions {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<AllowedReactions> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        forge_reads::reactions(&context.daemon, target).await
    }
}

/// The JSON the forge's API answers to `method` on `path`, below the API's
/// root, with `body`, sent with the caller's account for the repository.
/// `method` is POST with a body and GET without one by default.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Api {
    pub path: String,
    #[serde(default)]
    pub method: Option<HttpMethod>,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Api {
    const NAME: &'static str = "shoal/forge/api";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::forge_api");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Value;
}

impl Method for Api {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Value> {
        let request = RawRequest::new(self.method, self.path, self.body)
            .map_err(|refusal| current::invalid(format!("{refusal:#}")))?;
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        forge_reads::forge_api(&context.daemon, target, request).await
    }
}

/// Download an image or attached file from the repository's forge, such as
/// one in a PR's description, with the login Shoal uses there, and write it
/// to `output` where the client runs, replacing any file there. A relative
/// `output` is taken from the client's working directory. URLs on other
/// hosts are refused.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub url: String,
    pub output: PathBuf,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Download {
    const NAME: &'static str = "shoal/forge/download";
    const CLIENT: Option<&'static str> = Some("shoal_client::forge_reads::forge_download");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Written;
}

impl Method for Download {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Written> {
        let output = files::local(context.directory(), self.output)?;
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        let download = forge_reads::forge_download(&context.daemon, target, self.url).await?;
        forge_reads::save_download(&output, download)
    }
}
