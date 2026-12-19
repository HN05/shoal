//! Methods that choose the thread an agent's edits are for, and move edits
//! between threads.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{
    edits::Edit, protocol::ErrorCode, space_names::SpaceSelector, threads::Thread,
};

use super::super::{
    edits::edits_of,
    selectors::{EditSelector, ThreadSelector},
};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Make the edits of a space's agent from now on for a thread, or for none
/// without `thread`: the space `space`, else the caller's own. The thread
/// they are for then.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    #[serde(default)]
    pub thread: Option<ThreadSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Switch {
    const NAME: &'static str = "shoal/threads/switch";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::switch");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Thread>;
}

impl Method for Switch {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Thread>> {
        let space = current::own_space(context, self.space).await?;
        let thread = self.thread.map(|thread| thread.0);
        threads::switch(&context.daemon, space, thread).await
    }
}

/// The thread the edits of a space's agent are for, if any: the space
/// `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Current {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Current {
    const NAME: &'static str = "shoal/threads/current";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::current");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Thread>;
}

impl Method for Current {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Thread>> {
        let space = current::own_space(context, self.space).await?;
        threads::current(&context.daemon, space).await
    }
}

/// Put edits into a thread, out of any other. A bare number names an edit
/// of the space `space`, else of the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddEdits {
    pub thread: ThreadSelector,
    pub edits: Vec<EditSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for AddEdits {
    const NAME: &'static str = "shoal/threads/add_edits";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::add_edits");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for AddEdits {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let (edits, space) = edits_of(context, self.edits, self.space).await?;
        threads::add_edits(&context.daemon, self.thread.0, space, edits).await
    }
}

/// Take edits out of a thread. A bare number names an edit of the space
/// `space`, else of the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveEdits {
    pub thread: ThreadSelector,
    pub edits: Vec<EditSelector>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for RemoveEdits {
    const NAME: &'static str = "shoal/threads/remove_edits";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::remove_edits");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<Edit>;
}

impl Method for RemoveEdits {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Edit>> {
        let (edits, space) = edits_of(context, self.edits, self.space).await?;
        threads::remove_edits(&context.daemon, self.thread.0, space, edits).await
    }
}
