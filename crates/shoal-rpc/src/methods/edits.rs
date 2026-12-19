use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, edits};
use shoal_protocol::{
    edits::Edit, protocol::EditFilter, protocol::ErrorCode, space_names::SpaceSelector,
};

use super::threads::ThreadSelector;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the edits Shoal attributed in a space's worktree, the latest
/// first, with the agent, command or person that made each and the thread
/// it was for.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The space whose edits to list; else the caller's own.
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    /// Only the edits made for this thread.
    #[serde(default)]
    pub thread: Option<ThreadSelector>,
    /// With `thread`, only the edits since its post of this number,
    /// counted from 1.
    #[serde(default)]
    pub since: Option<u32>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/edits/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::edits::list");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let filter = EditFilter {
            space: current::optional_space(context, self.space).await?,
            thread: self.thread.map(|thread| thread.0),
            since: self.since,
        };
        edits::list(&context.daemon, filter).await
    }
}
