use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, leases};
use shoal_protocol::{
    protocol::ErrorCode,
    secrets::{SecretCatalog, SecretGrant, SecretRequest},
    space_names::SpaceSelector,
};

use super::acquired;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Grant a space's tools the secret `name`, which a secret that needs
/// approval asks for with `reason`; the space `space`, else the caller's
/// own. The value never reaches the caller.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Acquire {
    pub name: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Acquire {
    const NAME: &'static str = "shoal/leases/acquire_secret";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_secret");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SecretGrant;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SecretGrant> {
        let space = current::own_space(context, self.space).await?;
        let request = SecretRequest {
            reason: self.reason,
            source: None,
        };
        acquired(
            leases::acquire_secret(space, self.name, request)
                .send(&context.daemon)
                .await?,
        )
    }
}

/// Give up a space's grant of the secret `name`; the space `space`, else
/// the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_secret";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_secret");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        leases::release_secret(space, self.name)
            .send(&context.daemon)
            .await
    }
}

/// The secrets a space may ask for, and which need approval; the space
/// `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Catalog {
    const NAME: &'static str = "shoal/leases/secret_catalog";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::secret_catalog");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SecretCatalog;
}

impl Method for Catalog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SecretCatalog> {
        let space = current::own_space(context, self.space).await?;
        leases::secret_catalog(&context.daemon, space).await
    }
}
