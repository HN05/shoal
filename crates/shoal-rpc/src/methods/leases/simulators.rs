use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, leases};
use shoal_protocol::{
    protocol::ErrorCode,
    sim::{AuditEntry, SimRequest, Simulator, SimulatorCatalog, SimulatorOverview},
    space_names::SpaceSelector,
};

use super::acquired;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// Lease a simulator device for a space, under `name`; the space `space`,
/// else the caller's own. The same name returns the same device. `clean`
/// erases it first, which records `reason` in the audit trail.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Acquire {
    #[serde(default = "super::default_name")]
    pub name: String,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub clean: bool,
    #[serde(default)]
    pub reason: Option<String>,
    /// Keep a place in the queue; ask again until it is granted.
    #[serde(default)]
    pub queue: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Acquire {
    const NAME: &'static str = "shoal/leases/acquire_simulator";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_simulator");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = None;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Simulator;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Simulator> {
        let space = current::own_space(context, self.space).await?;
        let request = SimRequest {
            clean: self.clean,
            profile: self.profile,
            device: self.device,
            runtime: self.runtime,
            reason: self.reason,
            queue: self.queue,
            ..SimRequest::new(self.name)
        };
        acquired(
            leases::acquire_simulator(space, request)
                .send(&context.daemon)
                .await?,
        )
    }
}

/// Release a space's simulator lease `name`; the space `space`, else the
/// caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    #[serde(default = "super::default_name")]
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_simulator";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_simulator");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = None;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        leases::release_simulator(space, self.name)
            .send(&context.daemon)
            .await
    }
}

/// List the simulator leases of a space, else of every space the caller
/// reads.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/leases/simulators";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::simulators");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SimulatorOverview;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SimulatorOverview> {
        let space = current::optional_space(context, self.space).await?;
        leases::simulators(space).send(&context.daemon).await
    }
}

/// The simulator devices Shoal manages, those a space leases with
/// `space`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Devices {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Devices {
    const NAME: &'static str = "shoal/leases/simulator_devices";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::simulator_devices");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Simulator>;
}

impl Method for Devices {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Simulator>> {
        let space = current::optional_space(context, self.space).await?;
        leases::simulator_devices(&context.daemon, space).await
    }
}

/// The simulator profiles a space's repository configures and the
/// installed runtimes; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Catalog {
    const NAME: &'static str = "shoal/leases/simulator_catalog";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::simulator_catalog");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = SimulatorCatalog;
}

impl Method for Catalog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<SimulatorCatalog> {
        let space = current::own_space(context, self.space).await?;
        leases::simulator_catalog(&context.daemon, space).await
    }
}

fn most_audit_entries() -> u32 {
    50
}

/// Up to `limit` audited simulator changes, newest first, of a space or
/// of every space, older than the audit ID `before`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct History {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default = "most_audit_entries")]
    #[schemars(range(min = 1, max = 50))]
    pub limit: u32,
    #[serde(default)]
    pub before: Option<i64>,
}

impl Declaration for History {
    const NAME: &'static str = "shoal/leases/simulator_history";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::simulator_history");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<AuditEntry>;
}

impl Method for History {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<AuditEntry>> {
        let space = current::optional_space(context, self.space).await?;
        leases::simulator_history(&context.daemon, space, self.limit, self.before).await
    }
}
