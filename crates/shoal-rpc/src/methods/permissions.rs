//! What the caller may do without asking.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, permissions};
use shoal_protocol::{config::permissions::Permissions, protocol::ErrorCode};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// The effective permissions of the caller's own space, for an action in
/// the registered repository `repository` names when given. The user holds
/// every permission.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Held {
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Held {
    const NAME: &'static str = "shoal/permissions/held";
    const CLIENT: Option<&'static str> = Some("shoal_client::permissions::held_permissions");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Permissions;
}

impl Method for Held {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Permissions> {
        let repository = match self.repository {
            Some(named) => Some(current::repository_selector(context, &named).await?),
            None => None,
        };
        permissions::held_permissions(&context.daemon, repository).await
    }
}
