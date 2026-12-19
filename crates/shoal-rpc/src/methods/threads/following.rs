//! Methods that make a space hear a thread's new posts, or stop.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{protocol::ErrorCode, space_names::SpaceSelector, threads::Thread};

use super::{super::selectors::ThreadSelector, full};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Link a thread to a space as related, so the space's agent hears its new
/// posts: the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// The thread with its space, such as `s12/t3`.
    pub thread: ThreadSelector,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Link {
    const NAME: &'static str = "shoal/threads/link";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::link");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Link {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let thread = full(self.thread)?;
        let space = current::own_space(context, self.space).await?;
        threads::link(&context.daemon, space, thread).await
    }
}

/// Unlink a thread that a space links as related: the space `space`, else
/// the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unlink {
    /// The thread with its space, such as `s12/t3`.
    pub thread: ThreadSelector,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Unlink {
    const NAME: &'static str = "shoal/threads/unlink";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::unlink");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Unlink {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        let thread = full(self.thread)?;
        let space = current::own_space(context, self.space).await?;
        threads::unlink(&context.daemon, space, thread).await
    }
}
