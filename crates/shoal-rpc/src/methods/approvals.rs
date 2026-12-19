use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{approvals, connection::Daemon};
use shoal_protocol::{approvals::ApprovalRequest, protocol::ErrorCode, space_names::SpaceSelector};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the pending approval requests the caller decides, or those of a
/// space.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/approvals/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::list");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<ApprovalRequest>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<ApprovalRequest>> {
        let space = current::optional_space(context, self.space).await?;
        approvals::list(&context.daemon, space).await
    }
}
