use std::path::PathBuf;

use anyhow::{Context as _, Result};

use super::Reporter;
use crate::{
    caller::Caller,
    execution::{self, MergeResult},
    model::{MergeOptions, MergePlan, MergedBranch},
    protocol::operations::Step,
    protocol::operations::merge::{MergeAction, MergeEvent},
};
use shoal_protocol::space_names::SpaceSelector;

/// Carry out the merge of `workspace` that `options` describe a step at a
/// time, as the daemon answers, until the daemon ends it.
pub(super) async fn merge(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: MergeOptions,
    reporter: &Reporter<'_>,
) -> Result<()> {
    let mut event = MergeEvent::Begun;
    loop {
        let worker = reporter.id.to_owned();
        let action = crate::client::operations::step_merge(caller.paths, worker, event).await?;
        let Some(step) = action.step() else {
            return Ok(());
        };
        let taken = take(caller, (&workspace, &options), action, reporter).await;
        event = match taken {
            Ok(event) => event,
            Err(error) => MergeEvent::Failed {
                step,
                failure: crate::following::failure(error),
            },
        };
    }
}

async fn take(
    caller: Caller<'_>,
    (workspace, options): (&SpaceSelector, &MergeOptions),
    action: MergeAction,
    reporter: &Reporter<'_>,
) -> Result<MergeEvent> {
    match action {
        MergeAction::Merge => {
            reporter.step(Step::MergeStarted).await?;
            let options = MergeOptions {
                worker: Some(reporter.id.to_owned()),
                ..options.clone()
            };
            let merged = run_merge(caller, workspace.clone(), options).await?;
            Ok(MergeEvent::Merged {
                merged: Box::new(merged),
            })
        }
        MergeAction::Push { path, push, commit } => {
            reporter.step(Step::PushStarted).await?;
            crate::git::merge::push_merge(&path, &push, &commit).await?;
            reporter.reached(Step::Pushed).await?;
            Ok(MergeEvent::Pushed)
        }
        MergeAction::End => anyhow::bail!("a merge that ended takes no step"),
    }
}

async fn run_merge(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    options: MergeOptions,
) -> Result<MergedBranch> {
    let result = tempfile::NamedTempFile::new().context("create the merge result file")?;
    let code = execution::merge(caller, workspace, options, result.path().to_owned()).await?;
    let written = std::fs::read(result.path()).context("read the merge result")?;
    let merged: MergeResult = match written.is_empty() {
        true => Err(format!("merge exited with status {code}")),
        false => serde_json::from_slice(&written).context("read the merge result")?,
    };
    merged.map_err(anyhow::Error::msg)
}

pub async fn merge_worker(caller: Caller<'_>, plan: String, result: PathBuf) -> Result<i32> {
    let merged: MergeResult = finish(caller, plan)
        .await
        .map_err(|error| format!("{error:#}"));
    std::fs::write(&result, serde_json::to_vec(&merged)?)
        .with_context(|| format!("write {}", result.display()))?;
    Ok(if merged.is_ok() { 0 } else { 1 })
}

async fn finish(caller: Caller<'_>, plan: String) -> Result<MergedBranch> {
    anyhow::ensure!(
        caller.paths.is_scoped(),
        "merge worker requires a tracked execution"
    );
    crate::client::executions::check_merge(caller.paths).await?;
    let plan: MergePlan = serde_json::from_str(&plan)?;
    anyhow::ensure!(
        crate::env::own_space(caller.env).as_ref() == Some(&plan.workspace.id),
        "merge worker requires its authorized workspace"
    );
    crate::git::merge::finish_merge(plan).await
}
