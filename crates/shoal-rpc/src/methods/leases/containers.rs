use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_client::{
    connection::Daemon,
    leases::{self, ContainerAcquisition},
};
use shoal_protocol::{
    containers::{ContainerCatalog, ContainerOverview, Containers},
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

/// A space's containers once they run, or the port the daemon suggests
/// where one they reserve is taken.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContainersOutcome {
    Started {
        containers: Box<Containers>,
    },
    Suggested {
        suggestion: shoal_protocol::model::PortSuggestion,
    },
}

/// Start the Compose project a space's repository names, reserving its
/// ports, or return it when it runs; the space `space`, else the caller's
/// own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Acquire {
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Acquire {
    const NAME: &'static str = "shoal/leases/acquire_containers";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::acquire_containers");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ContainersOutcome;
}

impl Method for Acquire {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ContainersOutcome> {
        let space = current::own_space(context, self.space).await?;
        match leases::acquire_containers(space, self.reason)
            .send(&context.daemon)
            .await?
        {
            ContainerAcquisition::Started(containers) => {
                Ok(ContainersOutcome::Started { containers })
            }
            ContainerAcquisition::Suggested(suggestion) => {
                Ok(ContainersOutcome::Suggested { suggestion })
            }
            ContainerAcquisition::Approval(request) => Err(undecided(request)),
        }
    }
}

/// Stop a space's containers, keeping their volumes and ports; the space
/// `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/leases/release_containers";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::release_containers");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ();
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<()> {
        let space = current::own_space(context, self.space).await?;
        leases::release_containers(space)
            .send(&context.daemon)
            .await
    }
}

/// List the containers of a space, else of every space the caller reads.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/leases/containers";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::containers");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ContainerOverview;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ContainerOverview> {
        let space = crate::current::optional_space(context, self.space).await?;
        leases::containers(space).send(&context.daemon).await
    }
}

/// The Compose file and ports a space's repository configures; the space
/// `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Catalog {
    const NAME: &'static str = "shoal/leases/container_catalog";
    const CLIENT: Option<&'static str> = Some("shoal_client::leases::container_catalog");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ContainerCatalog;
}

impl Method for Catalog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ContainerCatalog> {
        let space = current::own_space(context, self.space).await?;
        leases::container_catalog(&context.daemon, space).await
    }
}
