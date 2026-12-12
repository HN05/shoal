mod elsewhere;
mod output;

use crate::cli::{
    args::changes::DiffArgs,
    leaf::{Effect, LeafCommand},
};
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use crate::{
    cli::{
        args::items::NamedItem,
        commands::items,
        context::Context,
        ui::{self, Acting, Fallback},
    },
    execution,
    forge::items::reference::ItemInput,
};
use shoal_git as git;
use shoal_protocol::model::DiffRun;
use shoal_protocol::space_names::SpaceSelector;

/// A thread's edits print as JSON; a workspace's diff passes Git's through.
impl LeafCommand for DiffArgs {
    const PATH: &'static [&'static str] = &["diff"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<shoal_protocol::edits::EditDiff>;
}

pub(in crate::cli::commands) async fn diff(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let reading = reading();
    let workspace = ui::select_workspace(ctx, workspace, Fallback::Picker(&reading));
    let base = (crate::client::diffs::diff_base(workspace.await?))
        .send(&ctx.paths)
        .await?;
    // Another machine has the worktree, so its Git writes the diff.
    if base.machine.is_some() {
        return elsewhere::diff(ctx, SpaceSelector::Id(base.workspace_id)).await;
    }
    let command = git::diff_command(base.commit.as_str());
    match base.run {
        DiffRun::Command => {
            let workspace = SpaceSelector::Id(base.workspace_id);
            shoal_workers::execution::run(ctx.caller(), workspace, command, None).await
        }
        DiffRun::Read => diff_untracked(&base.path, &command),
    }
}

/// Print the diff of the current space's PR, `pr.`, as its forge serves it.
pub(in crate::cli::commands) async fn current_pull_diff(ctx: &Context) -> Result<i32> {
    let url = ui::current_item(ctx, shoal_selectors::Current::Pr).await?;
    let item = NamedItem {
        kind: url.kind(),
        input: ItemInput::Url(url),
        repository: None,
    };
    pull_diff(ctx, Some(item)).await
}

/// Print the diff of the PR `item` names, or of the space's linked PR, as
/// its forge serves it.
pub(in crate::cli::commands) async fn pull_diff(
    ctx: &Context,
    item: Option<NamedItem>,
) -> Result<i32> {
    let item = pull_input(ctx, item).await?;
    let reading = {
        let item = item.clone();
        items::in_context(move |target| crate::client::diffs::pull_diff(target, item.clone()))
    };
    let target = items::select_item_target(ctx, None, None, item.as_ref(), &reading).await?;
    let here = std::env::current_dir().context("read the current directory")?;
    let diff = crate::client::diffs::pull_diff(target, item);
    let diff = diff.open(&ctx.paths).await?;
    output::write(ctx, &here, output::to_terminal(ctx), diff).await
}

/// What names the PR `item` in the request, as `view` resolves it.
async fn pull_input(ctx: &Context, item: Option<NamedItem>) -> Result<Option<ItemInput>> {
    match item {
        Some(item) => super::links::item_input(ctx, &item).await.map(Some),
        None => Ok(None),
    }
}

/// Read a workspace's diff without running anything there as the
/// workspace's, so no tracked execution counts it as its use.
fn diff_untracked(path: &Path, command: &[OsString]) -> Result<i32> {
    let mut diff = std::process::Command::new(&command[0]);
    crate::env::hand_down(&mut diff);
    let status = diff
        .args(&command[1..])
        .current_dir(path)
        .status()
        .context("run git diff")?;
    Ok(execution::exit_code(status))
}

/// A read of the base it diffs against, which another machine's workspace's
/// machine answers.
pub(super) fn reading() -> Acting {
    Acting::request(crate::client::diffs::diff_base)
}
