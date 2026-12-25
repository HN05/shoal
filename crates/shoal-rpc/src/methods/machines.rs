//! Whether a machine admits work and how it stays awake. Each acts on the
//! joined machine `machine` names, by its number, name or ID, else on this
//! one, which `m.` also names.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{caffeine, connection::Daemon, pause};
use shoal_protocol::{
    caffeine::{Caffeine, CaffeineEnd, KeepAwakeState},
    keep_awake::KeepAwake,
    pause::{Paused, Unpaused},
    protocol::ErrorCode,
    time::UnixTime,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

const UNPAUSE_ERRORS: &[ErrorCode] = &[
    ErrorCode::NotFound,
    ErrorCode::ScopeDenied,
    ErrorCode::NotReady,
];

/// Pause a machine: its work stops, with an alert naming where each space
/// went, and it admits no new work until it unpauses.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for Pause {
    const NAME: &'static str = "shoal/machines/pause";
    const CLIENT: Option<&'static str> = Some("shoal_client::pause::pause");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Paused;
}

impl Method for Pause {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Paused> {
        pause::pause(&context.daemon, current::machine(self.machine)).await
    }
}

/// Unpause a machine: it admits work again and restores the agents the
/// pause stopped there. `paused_since` is absent when it was not paused.
/// It refuses with `not_ready` until the pause has handed its spaces over.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unpause {
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for Unpause {
    const NAME: &'static str = "shoal/machines/unpause";
    const CLIENT: Option<&'static str> = Some("shoal_client::pause::unpause");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = UNPAUSE_ERRORS;
    type Result = Unpaused;
}

impl Method for Unpause {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Unpaused> {
        pause::unpause(&context.daemon, current::machine(self.machine)).await
    }
}

/// Put the keep-awake `level` in effect on a machine, whatever its config
/// says, until `until`, else until it next wakes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Caffeinate {
    pub level: KeepAwake,
    #[serde(default)]
    pub until: Option<UnixTime>,
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for Caffeinate {
    const NAME: &'static str = "shoal/machines/caffeinate";
    const CLIENT: Option<&'static str> = Some("shoal_client::caffeine::caffeinate");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("level");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Caffeine;
}

impl Method for Caffeinate {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Caffeine> {
        let ends = self.until.map_or(CaffeineEnd::NextWake, CaffeineEnd::At);
        let machine = current::machine(self.machine);
        caffeine::caffeinate(&context.daemon, machine, self.level, ends).await
    }
}

/// A machine's configured keep-awake level, with the caffeine in effect
/// over it, if any.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepAwakeLevel {
    #[serde(default)]
    pub machine: Option<String>,
}

impl Declaration for KeepAwakeLevel {
    const NAME: &'static str = "shoal/machines/keep_awake_level";
    const CLIENT: Option<&'static str> = Some("shoal_client::caffeine::keep_awake");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = KeepAwakeState;
}

impl Method for KeepAwakeLevel {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<KeepAwakeState> {
        caffeine::keep_awake(&context.daemon, current::machine(self.machine)).await
    }
}
