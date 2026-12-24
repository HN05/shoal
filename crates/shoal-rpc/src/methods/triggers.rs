//! Triggers, those of the repository the space `space` works in or of the
//! registered repository `repository` names, else of the one the client
//! runs in, and the global config's. A trigger of the repository comes
//! before a global one of its name.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, triggers};
use shoal_protocol::{
    protocol::ErrorCode,
    space_names::SpaceSelector,
    triggers::{Fired, TriggerStatus, WebhookRequest},
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::ScopeDenied];

/// Every trigger with its state.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/triggers/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::triggers::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<TriggerStatus>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<TriggerStatus>> {
        let place = current::repository_place(context, self.space, self.repository).await?;
        triggers::list(&context.daemon, place).await
    }
}

/// Pause the trigger `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Pause {
    const NAME: &'static str = "shoal/triggers/pause";
    const CLIENT: Option<&'static str> = Some("shoal_client::triggers::set_paused");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = TriggerStatus;
}

impl Method for Pause {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<TriggerStatus> {
        let place = current::repository_place(context, self.space, self.repository).await?;
        triggers::set_paused(&context.daemon, place, self.name, true).await
    }
}

/// Resume the paused trigger `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    pub name: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Resume {
    const NAME: &'static str = "shoal/triggers/resume";
    const CLIENT: Option<&'static str> = Some("shoal_client::triggers::set_paused");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = TriggerStatus;
}

impl Method for Resume {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<TriggerStatus> {
        let place = current::repository_place(context, self.space, self.repository).await?;
        triggers::set_paused(&context.daemon, place, self.name, false).await
    }
}

/// Fire the trigger `name` now: each firing's run, or the filter condition
/// that dropped it. A webhook trigger receives a request of `body` and
/// `headers`, an empty one without either. An `unowned_issue` trigger fires
/// once for each issue it matches while unowned.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub name: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Run {
    const NAME: &'static str = "shoal/triggers/run";
    const CLIENT: Option<&'static str> = Some("shoal_client::triggers::run");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("name");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Fired>;
}

impl Method for Run {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Fired>> {
        let place = current::repository_place(context, self.space, self.repository).await?;
        let sample = webhook_request(self.body, self.headers);
        triggers::run(&context.daemon, place, self.name, sample).await
    }
}

fn webhook_request(
    body: Option<String>,
    headers: BTreeMap<String, String>,
) -> Option<WebhookRequest> {
    if body.is_none() && headers.is_empty() {
        return None;
    }
    Some(WebhookRequest {
        headers: headers.into_iter().collect(),
        query: Vec::new(),
        body: body.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests;
