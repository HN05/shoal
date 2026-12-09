//! Finding the workspace and the running demos a demo command acts on.
use anyhow::{Result, bail};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        context::Context,
        ui::{self, Acting, Fallback},
    },
    demos,
    model::Workspace,
};
use shoal_protocol::demos::{DemoUse, Running};
use shoal_protocol::space_names::SpaceSelector;

/// The running demo `name` of `workspace`, which the caller looks up to do
/// what `purpose` says with it.
pub(super) async fn named(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
    name: &str,
    purpose: DemoUse,
) -> Result<Running> {
    let acting = looking(purpose);
    let id = ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&acting)).await?;
    let workspace = crate::client::workspaces::inspect(id.clone())
        .send(&ctx.paths)
        .await?
        .workspace;
    find(
        running(ctx, Some(&workspace), purpose).await?,
        name,
        Some(&workspace),
    )
}

pub(super) fn find(
    demos: Vec<Running>,
    name: &str,
    workspace: Option<&Workspace>,
) -> Result<Running> {
    let mut matching: Vec<_> = demos
        .into_iter()
        .filter(|demo| demo.launch.name == name)
        .collect();
    match (matching.len(), workspace) {
        (0, Some(workspace)) => bail!("{} has no running demo {name}", workspace.name),
        (0, None) => bail!("no demo {name} is running"),
        (1, _) => Ok(matching.remove(0)),
        _ => bail!("several workspaces run a demo {name}; pass --workspace"),
    }
}

pub(super) async fn scope(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
) -> Result<Option<Workspace>> {
    let id = match workspace {
        Some(selector) => Some(ui::explicit_workspace(ctx, selector).await?),
        // A workspace process selects as start and stop do: the directory's
        // workspace, which may be a child of its own, otherwise its own.
        None if ctx.paths.is_scoped() => {
            Some(ui::select_workspace(ctx, None, Fallback::CurrentDirectoryOnly).await?)
        }
        None => {
            let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
                .await?
                .into_workspaces();
            crate::workspace_context::of_directory(&workspaces, ctx.workspace_scoping())?
                .map(|workspace| SpaceSelector::id(&workspace.id))
        }
    };
    match id {
        Some(id) => Ok(Some(
            crate::client::workspaces::inspect(id)
                .send(&ctx.paths)
                .await?
                .workspace,
        )),
        None => Ok(None),
    }
}

pub(super) async fn running(
    ctx: &Context,
    workspace: Option<&Workspace>,
    purpose: DemoUse,
) -> Result<Vec<Running>> {
    let workspace = workspace.map(|workspace| SpaceSelector::id(&workspace.id));
    demos::running(&ctx.paths, workspace, purpose).await
}

/// A demo's screen is read, and its keys typed, through this machine's terminal
/// host, for the caller to do what `purpose` says with it.
pub(super) fn looking(purpose: DemoUse) -> Acting {
    Acting::here(move |workspace| crate::client::demos::listed(workspace, purpose))
}
