//! Reading a CI run, its jobs and their logs, and a PR's check logs.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{ci, connection::Daemon, views};
use shoal_protocol::{
    forge::{
        ci::{
            checks::CheckLog,
            run_action::Run,
            run_view::{JobRef, RunJob},
        },
        items::{
            link::{LinkKind, Selection},
            reference::ItemInput,
        },
    },
    protocol::{ErrorCode, RepoTarget},
    space_names::SpaceSelector,
};

use super::{ERRORS, named, named_optional};
use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// The run `text` names, and the repository it reads it in: that of the
/// run's URL, else where [`current::repo_target`] finds from `space` and
/// `repository`.
async fn run_target<D: Daemon>(
    context: &Context<D>,
    text: &str,
    space: Option<SpaceSelector>,
    repository: Option<String>,
) -> anyhow::Result<(RepoTarget, ItemInput)> {
    let run = named(context, text, LinkKind::Ci).await?;
    let target = current::repo_target(context, space, repository, Some(&run)).await?;
    Ok((target, run))
}

/// A CI run, without its jobs, which `shoal/ci/jobs` reads.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadRun {
    /// The run's URL or selector, such as `ci2765`.
    pub run: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ReadRun {
    const NAME: &'static str = "shoal/ci/run";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::run");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("run");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Run;
}

impl Method for ReadRun {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Run> {
        let (target, run) = run_target(context, &self.run, self.space, self.repository).await?;
        ci::run(target, run).send(&context.daemon).await
    }
}

/// The jobs of a CI run, with each one's state.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Jobs {
    /// The run's URL or selector, such as `ci2765`.
    pub run: String,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Jobs {
    const NAME: &'static str = "shoal/ci/jobs";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::jobs");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("run");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<RunJob>;
}

impl Method for Jobs {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<RunJob>> {
        let (target, run) = run_target(context, &self.run, self.space, self.repository).await?;
        ci::jobs(target, run).send(&context.daemon).await
    }
}

/// The whole log of a CI run's job, by its `id` or `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobLog {
    /// The run's URL or selector, such as `ci2765`.
    pub run: String,
    pub job: JobRef,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for JobLog {
    const NAME: &'static str = "shoal/ci/job_log";
    const CLIENT: Option<&'static str> = Some("shoal_client::views::job_log");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("run");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = CheckLog;
}

impl Method for JobLog {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<CheckLog> {
        let (target, run) = run_target(context, &self.run, self.space, self.repository).await?;
        views::job_log(&context.daemon, &target, &run, self.job).await
    }
}

/// The log tail (at most 8 KiB) of the failed check `check` on the head
/// of `pr`. Omit `pr` to use the space's sole assigned PR.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckLogOf {
    pub check: String,
    /// The PR's URL or selector, such as `pr12`, or `pr.` for the PR of the
    /// client's working directory.
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for CheckLogOf {
    const NAME: &'static str = "shoal/ci/check_log";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::check_log");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("check");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = CheckLog;
}

impl Method for CheckLogOf {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<CheckLog> {
        let pr = named_optional(context, self.pr.as_deref(), LinkKind::Pr).await?;
        let target =
            current::repo_target(context, self.space, self.repository, pr.as_ref()).await?;
        let selection = Selection {
            kind: Some(LinkKind::Pr),
            input: pr,
        };
        ci::check_log(&context.daemon, target, selection, self.check).await
    }
}
