//! Methods that change who takes part in a thread, or reopen it.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{
    protocol::ErrorCode,
    space_names::SpaceSelector,
    threads::{Resolving, Thread},
};

use super::super::selectors::ThreadSelector;
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Hand the caller's role in a thread, its opener's or holder's, to the
/// space `to`, else to the caller's coordinator. The caller stays linked
/// to the thread unless `unlink`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Forward {
    pub thread: ThreadSelector,
    #[serde(default)]
    pub to: Option<SpaceSelector>,
    /// Why, which the new party reads first.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub unlink: bool,
    /// The space the caller forwards as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Forward {
    const NAME: &'static str = "shoal/threads/forward";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::forward");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Forward {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let to = current::optional_space(context, self.to).await?;
        let from = current::optional_space(context, self.from).await?;
        let daemon = &context.daemon;
        threads::forward(
            daemon,
            self.thread.0,
            to,
            self.note,
            self.unlink,
            from,
            current::written_in(context),
        )
        .await
    }
}

/// Bring spaces into a thread as participants, space 0 for the user, who
/// read it and hear its posts from then on.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Invite {
    pub thread: ThreadSelector,
    pub spaces: Vec<SpaceSelector>,
    /// Why, which the invited read first.
    #[serde(default)]
    pub note: Option<String>,
    /// The space the caller invites as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Invite {
    const NAME: &'static str = "shoal/threads/invite";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::invite");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Invite {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let mut spaces = Vec::with_capacity(self.spaces.len());
        for space in self.spaces {
            spaces.push(current::space(context, space).await?);
        }
        let from = current::optional_space(context, self.from).await?;
        threads::invite(
            &context.daemon,
            self.thread.0,
            spaces,
            self.note,
            from,
            current::written_in(context),
        )
        .await
    }
}

/// Reopen a thread the caller resolved.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reopen {
    pub thread: ThreadSelector,
    /// The space the caller reopens it as, for a caller without a scope.
    #[serde(default)]
    pub from: Option<SpaceSelector>,
}

impl Declaration for Reopen {
    const NAME: &'static str = "shoal/threads/reopen";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::resolve");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Reopen {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let from = current::optional_space(context, self.from).await?;
        let daemon = &context.daemon;
        threads::resolve(daemon, self.thread.0, None, Resolving::default(), from).await
    }
}
