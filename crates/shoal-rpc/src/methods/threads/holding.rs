//! Methods that keep a thread whatever its holders.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, threads};
use shoal_protocol::{protocol::ErrorCode, threads::Thread};

use super::super::selectors::ThreadSelector;
use crate::{
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Keep a thread whatever its holders, as the caller's hold with `reason`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    pub thread: ThreadSelector,
    #[serde(default)]
    pub reason: Option<String>,
}

impl Declaration for Hold {
    const NAME: &'static str = "shoal/threads/hold";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::hold");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Hold {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        threads::hold(&context.daemon, self.thread.0, self.reason).await
    }
}

/// Release the caller's hold on a thread; the thread as the release leaves
/// it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub thread: ThreadSelector,
}

impl Declaration for Release {
    const NAME: &'static str = "shoal/threads/release";
    const CLIENT: Option<&'static str> = Some("shoal_client::threads::release");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("thread");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Thread;
}

impl Method for Release {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Thread> {
        threads::release(&context.daemon, self.thread.0).await
    }
}
