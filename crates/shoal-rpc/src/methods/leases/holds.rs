use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, leases};
use shoal_protocol::{model::SpaceHold, protocol::ErrorCode, space_names::SpaceSelector};

use super::acquired;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Keep a space from cleanup under the hold `name`; the space `space`,
/// else the caller's own. A hold on the caller's own space asks its
/// coordinator first.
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
    const NAME: &'static str = "shoal/leases/acquire_hold";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_hold");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SpaceHold;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SpaceHold> {
        let space = current::own_space(context, self.space).await?;
        acquired(
            leases::acquire_hold(space, self.name, self.reason)
                .send(&context.daemon)
                .await?,
        )
    }
}

/// Release a space's hold `name`; the space `space`, else the caller's
/// own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_hold";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_hold");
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
        leases::release_hold(space, self.name)
            .send(&context.daemon)
            .await
    }
}

/// List a space's holds; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/leases/holds";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::holds");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<SpaceHold>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<SpaceHold>> {
        let space = current::own_space(context, self.space).await?;
        leases::holds(space).send(&context.daemon).await
    }
}
