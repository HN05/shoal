use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, progress};
use shoal_protocol::{
    progress::{PlanStep, Progress, ProgressChange, StepNumber, StepState},
    protocol::ErrorCode,
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Read a space's progress: its status line, steps and blockers; the
/// space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Show {
    const NAME: &'static str = "shoal/progress/show";
    const CLIENT: Option<&'static str> = Some("shoal_client::progress::get");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Progress>;
}

impl Method for Show {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Progress>> {
        let space = current::own_space(context, self.space).await?;
        progress::get(space).send(&context.daemon).await
    }
}

/// Set a space's status line, one line in the agent's words, or clear it
/// without `status`; the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetStatus {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for SetStatus {
    const NAME: &'static str = "shoal/progress/set_status";
    const CLIENT: Option<&'static str> = Some("shoal_client::progress::set");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Progress>;
}

impl Method for SetStatus {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Progress>> {
        let status = self.status.filter(|status| !status.is_empty());
        if let Some(status) = &status {
            shoal_protocol::progress::validate_line("status lines", status)?;
        }
        change(context, self.space, ProgressChange::Status(status)).await
    }
}

/// A step of a space's plan.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewStep {
    pub name: String,
    pub state: StepState,
}

/// Replace a space's plan with `steps`, in order; the space `space`, else
/// the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSteps {
    pub steps: Vec<NewStep>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for SetSteps {
    const NAME: &'static str = "shoal/progress/set_steps";
    const CLIENT: Option<&'static str> = Some("shoal_client::progress::set");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("steps");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Progress>;
}

impl Method for SetSteps {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Progress>> {
        let mut steps = Vec::with_capacity(self.steps.len());
        for step in self.steps {
            let name = step.name.trim().to_owned();
            shoal_protocol::progress::validate_line("step names", &name)?;
            steps.push(PlanStep {
                name,
                state: step.state,
                key: None,
            });
        }
        change(context, self.space, ProgressChange::Steps(steps)).await
    }
}

/// Record what blocks a space, or one of its steps with `step`: an issue,
/// PR or CI run by its selector or URL, or a space by its selector, with a
/// one-line `reason`. The space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddBlocker {
    pub blocker: String,
    pub reason: String,
    #[serde(default)]
    pub step: Option<StepNumber>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for AddBlocker {
    const NAME: &'static str = "shoal/progress/add_blocker";
    const CLIENT: Option<&'static str> = Some("shoal_client::progress::set");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("blocker");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Progress>;
}

impl Method for AddBlocker {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Progress>> {
        shoal_protocol::progress::validate_line("blocker reasons", &self.reason)?;
        let space = current::own_space(context, self.space).await?;
        let blocker = current::blocker(context, self.blocker, &space).await?;
        let change = ProgressChange::AddBlocker {
            blocker,
            step: self.step,
            reason: self.reason,
        };
        change_of(context, space, change).await
    }
}

/// Remove a blocker of a space, or of one of its steps with `step`; the
/// space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveBlocker {
    pub blocker: String,
    #[serde(default)]
    pub step: Option<StepNumber>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for RemoveBlocker {
    const NAME: &'static str = "shoal/progress/remove_blocker";
    const CLIENT: Option<&'static str> = Some("shoal_client::progress::set");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("blocker");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Option<Progress>;
}

impl Method for RemoveBlocker {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Option<Progress>> {
        let space = current::own_space(context, self.space).await?;
        let blocker = current::blocker(context, self.blocker, &space).await?;
        let change = ProgressChange::RemoveBlocker {
            blocker,
            step: self.step,
        };
        change_of(context, space, change).await
    }
}

async fn change<D: Daemon>(
    context: &Context<D>,
    space: Option<SpaceSelector>,
    change: ProgressChange,
) -> anyhow::Result<Option<Progress>> {
    let space = current::own_space(context, space).await?;
    change_of(context, space, change).await
}

async fn change_of<D: Daemon>(
    context: &Context<D>,
    space: SpaceSelector,
    change: ProgressChange,
) -> anyhow::Result<Option<Progress>> {
    progress::set(space, change).send(&context.daemon).await
}
