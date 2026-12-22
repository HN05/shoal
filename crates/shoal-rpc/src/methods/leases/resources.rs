use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, leases};
use shoal_protocol::{
    protocol::ErrorCode,
    resources::{
        Catalog as PoolCatalog, LockMode, Overview, ResourceKind, ResourceLease, ResourceRequest,
    },
    space_names::SpaceSelector,
};

use super::acquired;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Lease a permit of the resource pool `pool` for a space, under `name`;
/// the space `space`, else the caller's own. The same name returns the
/// same lease. An `rwlock` pool takes `mode`, `write` unless given.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Acquire {
    pub pool: String,
    #[serde(default = "super::default_name")]
    pub name: String,
    /// The member of the pool to lease.
    #[serde(default)]
    pub member: Option<String>,
    #[serde(default)]
    pub mode: Option<LockMode>,
    /// Lease only a member of this kind.
    #[serde(default)]
    pub kind: Option<ResourceKind>,
    #[serde(default)]
    pub reason: Option<String>,
    /// Keep a place in the pool's queue; ask again until it is granted.
    #[serde(default)]
    pub queue: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Acquire {
    const NAME: &'static str = "shoal/leases/acquire_resource";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_resource");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("pool");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ResourceLease;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ResourceLease> {
        let space = current::own_space(context, self.space).await?;
        let request = ResourceRequest {
            mode: self.mode,
            kind: self.kind,
            pool: self.pool,
            name: self.name,
            resource: self.member,
            reason: self.reason,
            queue: self.queue,
        };
        acquired(
            leases::acquire_resource(space, request)
                .send(&context.daemon)
                .await?,
        )
    }
}

/// Release a space's lease `name` of the pool `pool`; the space `space`,
/// else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub pool: String,
    #[serde(default = "super::default_name")]
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_resource";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_resource");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("pool");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        leases::release_resource(space, self.pool, self.name)
            .send(&context.daemon)
            .await
    }
}

/// List a space's resource leases and the pools' capacity; the space
/// `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/leases/resources";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::resources");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Overview;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Overview> {
        let space = current::own_space(context, self.space).await?;
        leases::resources(space).send(&context.daemon).await
    }
}

/// The resource pools a space's repository configures; the space `space`,
/// else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Catalog {
    const NAME: &'static str = "shoal/leases/resource_catalog";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::resource_catalog");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PoolCatalog;
}

impl Method for Catalog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PoolCatalog> {
        let space = current::own_space(context, self.space).await?;
        leases::resource_catalog(&context.daemon, space).await
    }
}
