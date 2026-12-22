use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, sleep};
use shoal_protocol::{
    protocol::ErrorCode,
    sleep::{Slept, WakeTimer},
    space_names::SpaceSelector,
    state::Sleep,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// How a space's agent sleeps. A sleeping agent may also take a timer,
/// which replaces its timer and sends its message when due.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SleepMode {
    /// Asleep from the end of its turn until its next turn starts.
    Turn {
        #[serde(default)]
        timer: Option<WakeTimer>,
    },
    /// Back to sleep after every turn, until it wakes.
    Permanent {
        #[serde(default)]
        timer: Option<WakeTimer>,
    },
    /// Asleep, with updates queued, until it wakes; with `interrupt`, its
    /// current turn ends at once, which only a space above may ask.
    Manual {
        #[serde(default)]
        interrupt: bool,
        #[serde(default)]
        timer: Option<WakeTimer>,
    },
    /// Awake, its timer cancelled; an agent that Shoal stopped comes back.
    Awake {},
}

/// Put a space's agent to sleep, or wake it; the space `space`, else the
/// caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Set {
    pub mode: SleepMode,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Set {
    const NAME: &'static str = "shoal/sleep/set";
    const CLIENT: Option<&'static str> = Some("shoal_client::sleep::set");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("mode");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Slept;
}

impl Method for Set {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Slept> {
        let (mode, timer, interrupt) = match self.mode {
            SleepMode::Turn { timer } => (Some(Sleep::Turn), timer, false),
            SleepMode::Permanent { timer } => (Some(Sleep::Permanent), timer, false),
            SleepMode::Manual { interrupt, timer } => (Some(Sleep::Manual), timer, interrupt),
            SleepMode::Awake {} => (None, None, false),
        };
        let space = current::own_space(context, self.space).await?;
        sleep::set(space, mode, timer, interrupt)
            .send(&context.daemon)
            .await
    }
}
