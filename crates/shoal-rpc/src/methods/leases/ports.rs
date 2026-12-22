use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_client::{
    connection::Daemon,
    leases::{self, PortAcquisition},
};
use shoal_protocol::{
    config::repo::ConflictPolicy,
    model::{PortCatalog, PortOverview, PortRequest, PortReservation, PortSuggestion},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use super::undecided;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// A port reserved, or the one the daemon suggests where the requested
/// port is taken.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PortOutcome {
    Reserved { reservation: PortReservation },
    Suggested { suggestion: PortSuggestion },
}

/// Reserve the port `name` for a space, `port` when given; the space
/// `space`, else the caller's own. Asking again returns the same port.
/// Where the requested port is taken, the result suggests another, which a
/// second request with that `port` reserves.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Acquire {
    pub name: String,
    #[serde(default)]
    pub port: Option<u16>,
    /// The variable that carries the port to the space's commands.
    #[serde(default)]
    pub env_var: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub on_conflict: Option<ConflictPolicy>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Acquire {
    const NAME: &'static str = "shoal/leases/acquire_port";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_port");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PortOutcome;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PortOutcome> {
        let space = current::own_space(context, self.space).await?;
        let request = PortRequest {
            port: self.port,
            env_var: self.env_var,
            reason: self.reason,
            on_conflict: self.on_conflict,
        };
        match leases::acquire_port(space, self.name, request)
            .send(&context.daemon)
            .await?
        {
            PortAcquisition::Reserved(reservation) => Ok(PortOutcome::Reserved { reservation }),
            PortAcquisition::Suggested(suggestion) => Ok(PortOutcome::Suggested { suggestion }),
            PortAcquisition::Approval(request) => Err(undecided(request)),
        }
    }
}

/// Release a space's port `name`; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_port";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_port");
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
        leases::release_port(space, self.name)
            .send(&context.daemon)
            .await
    }
}

/// List a space's port reservations; the space `space`, else the caller's
/// own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/leases/ports";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::ports");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PortOverview;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PortOverview> {
        let space = current::own_space(context, self.space).await?;
        leases::ports(space).send(&context.daemon).await
    }
}

/// The ports a space's repository configures, with their defaults; the
/// space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Catalog {
    const NAME: &'static str = "shoal/leases/port_catalog";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::port_catalog");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = PortCatalog;
}

impl Method for Catalog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<PortCatalog> {
        let space = current::own_space(context, self.space).await?;
        leases::port_catalog(space).send(&context.daemon).await
    }
}
