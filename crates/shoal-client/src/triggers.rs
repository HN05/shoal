use anyhow::Result;
use shoal_protocol::protocol::{ItemContext, TriggerMethod};
use shoal_protocol::triggers::{Fired, TriggerStatus, WebhookRequest};

use crate::connection::{Daemon, request};

pub async fn list(
    daemon: &impl Daemon,
    context: Option<ItemContext>,
) -> Result<Vec<TriggerStatus>> {
    request(daemon, TriggerMethod::ListTriggers { context }).await
}

pub async fn set_paused(
    daemon: &impl Daemon,
    context: Option<ItemContext>,
    name: String,
    paused: bool,
) -> Result<TriggerStatus> {
    request(
        daemon,
        TriggerMethod::PauseTrigger {
            context,
            name,
            paused,
        },
    )
    .await
}

/// Fire the trigger `name` now, a webhook trigger with `sample` as its
/// request: each firing's run, or the filter condition that dropped it.
pub async fn run(
    daemon: &impl Daemon,
    context: Option<ItemContext>,
    name: String,
    sample: Option<WebhookRequest>,
) -> Result<Vec<Fired>> {
    request(
        daemon,
        TriggerMethod::RunTrigger {
            context,
            name,
            request: sample,
        },
    )
    .await
}
