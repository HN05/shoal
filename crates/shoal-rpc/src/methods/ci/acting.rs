//! Changes to CI runs and to the checks on a PR's head.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{ci, connection::Daemon};
use shoal_protocol::{
    forge::{
        ci::{CiActed, CiAction, approval::RunsApproved, run_action::RunActed},
        items::link::LinkKind,
    },
    protocol::{ApprovedRuns, ErrorCode},
    space_names::SpaceSelector,
};

use super::{ERRORS, named, named_optional};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// Rerun or cancel the CI run `run` names; `failed` reruns only its failed
/// jobs, and GitLab retries only those.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActOnRun {
    /// The run's URL or selector, such as `ci2765`.
    pub run: String,
    pub action: CiAction,
    #[serde(default)]
    pub failed: bool,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ActOnRun {
    const NAME: &'static str = "shoal/ci/act_on_run";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::act_on_run");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("run");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RunActed;
}

impl Method for ActOnRun {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RunActed> {
        let run = named(context, &self.run, LinkKind::Ci).await?;
        let target = current::repo_target(context, self.space, self.repository, Some(&run)).await?;
        (ci::act_on_run(target, run, self.action, self.failed))
            .send(&context.daemon)
            .await
    }
}

/// Rerun the failed or cancel the running checks of `checks`, by default
/// all, on the head of the PR `pr` names, by default the space's linked PR.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActOnChecks {
    pub action: CiAction,
    /// The PR's URL or selector, such as `pr12`.
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub checks: Vec<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ActOnChecks {
    const NAME: &'static str = "shoal/ci/act_on_checks";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::act_on_checks");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = CiActed;
}

impl Method for ActOnChecks {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<CiActed> {
        let pr = named_optional(context, self.pr.as_deref(), LinkKind::Pr).await?;
        let target =
            current::repo_target(context, self.space, self.repository, pr.as_ref()).await?;
        (ci::act_on_checks(target, pr, self.action, self.checks))
            .send(&context.daemon)
            .await
    }
}

/// Approve the run `run` names, or every run that waits for approval on
/// the head of the PR `pr` names, by default the space's linked PR; naming
/// both fails with `invalid_target`. The
/// user approves with their own login; a workspace's process approves as
/// the agent account, as its `ci_approve` permission allows.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Approve {
    /// The run's URL or selector, such as `ci2765`.
    #[serde(default)]
    pub run: Option<String>,
    /// The PR's URL or selector, such as `pr12`.
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Approve {
    const NAME: &'static str = "shoal/ci/approve";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::approve");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RunsApproved;
}

impl Method for Approve {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RunsApproved> {
        if self.run.is_some() && self.pr.is_some() {
            let message = "name either a run or a PR whose runs to approve, not both";
            return Err(current::invalid(message.to_owned()));
        }
        let runs = match self.run {
            Some(run) => ApprovedRuns::Run(named(context, &run, LinkKind::Ci).await?),
            None => {
                let pr = named_optional(context, self.pr.as_deref(), LinkKind::Pr).await?;
                ApprovedRuns::Pr(pr)
            }
        };
        let item = runs.item();
        let target = current::repo_target(context, self.space, self.repository, item).await?;
        ci::approve(target, runs).send(&context.daemon).await
    }
}
