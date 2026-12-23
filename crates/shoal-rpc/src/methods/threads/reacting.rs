//! Reactions on a thread's posts.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{
    protocol::ErrorCode,
    space_names::SpaceSelector,
    threads::{ReactionName, Thread},
};

use super::super::selectors::ThreadSelector;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Add the caller's reaction to a thread's post, or with `remove`, take it
/// back; the thread then.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct React {
    pub thread: ThreadSelector,
    /// The post's number in the thread, from 1.
    pub post: u32,
    pub reaction: ReactionName,
    #[serde(default)]
    pub remove: bool,
    /// The space the caller reacts as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for React {
    const NAME: &'static str = "shoal/threads/react";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::react");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for React {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let from = current::optional_space(context, self.from).await?;
        let daemon = &context.daemon;
        threads::react(
            daemon,
            self.thread.0,
            self.post,
            self.reaction,
            self.remove,
            from,
        )
        .await
    }
}
