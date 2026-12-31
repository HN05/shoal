//! CI runs and checks of a repository, each acting where
//! [`current::repo_target`] finds from `space` and `repository`.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{ci, connection::Daemon};
use shoal_protocol::{
    forge::{
        ci::{run::StartedRun, run_action::Run, run_view::RunFilter},
        items::{link::LinkKind, reference::ItemInput},
    },
    protocol::{ErrorCode, RunsOf},
    space_names::SpaceSelector,
};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

pub mod acting;
pub mod reading;

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// The item `text` names, as [`current::item_input`] takes it, when it is
/// of `kind`; another kind fails with `invalid_target`.
async fn named<D: Daemon>(
    context: &Context<D>,
    text: &str,
    kind: LinkKind,
) -> anyhow::Result<ItemInput> {
    let (named, item) = current::item_input(context, text).await?;
    if named != kind {
        let (named, kind) = (a(named.noun()), a(kind.noun()));
        return Err(current::invalid(format!(
            "{text} names {named}, where {kind} belongs"
        )));
    }
    Ok(item)
}

fn a(noun: &str) -> String {
    match noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
        true => format!("an {noun}"),
        false => format!("a {noun}"),
    }
}

/// [`named`] of `text`, when given.
async fn named_optional<D: Daemon>(
    context: &Context<D>,
    text: Option<&str>,
    kind: LinkKind,
) -> anyhow::Result<Option<ItemInput>> {
    match text {
        Some(text) => Ok(Some(named(context, text, kind).await?)),
        None => Ok(None),
    }
}

fn ten() -> usize {
    10
}

/// The newest CI runs of a repository: on the head of the PR `pr` names,
/// else on `branch`, by default the space's branch, without one its
/// linked PR's head, or else the repository's default branch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The PR's URL or selector, such as `pr12`.
    #[serde(default)]
    pub pr: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// Only this workflow file's runs; GitLab has none.
    #[serde(default)]
    pub workflow: Option<String>,
    #[serde(default = "ten")]
    #[schemars(range(min = 1, max = 100))]
    pub limit: usize,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/ci/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::runs");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<Run>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<Run>> {
        let pr = named_optional(context, self.pr.as_deref(), LinkKind::Pr).await?;
        let target =
            current::repo_target(context, self.space, self.repository, pr.as_ref()).await?;
        let filter = RunFilter {
            branch: self.branch,
            workflow: self.workflow,
            commit: None,
            limit: self.limit,
        };
        let of = pr.map_or(RunsOf::Branch, RunsOf::Pull);
        ci::runs(target, of, filter).send(&context.daemon).await
    }
}

/// Start a run of `workflow` on `branch`, by default the branch a
/// workflow file's URL names, the space's, the only one a workspace's
/// process may run on, or else the repository's default branch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// The workflow file or ID, such as `ci.yml`, a Bitbucket custom
    /// pipeline, or the web URL of a workflow or its file, also of another
    /// repository; GitLab runs the branch's pipeline and takes none.
    #[serde(default)]
    pub workflow: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Start {
    const NAME: &'static str = "shoal/ci/start";
    const CLIENT: Option<&'static str> = Some("shoal_client::ci::start");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = StartedRun;
}

impl Method for Start {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<StartedRun> {
        let target = current::repo_target(context, self.space, self.repository, None).await?;
        (ci::start(target, self.workflow, self.branch, self.inputs))
            .send(&context.daemon)
            .await
    }
}
