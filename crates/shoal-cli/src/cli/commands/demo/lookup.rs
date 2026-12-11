use anyhow::{Result, bail};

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

pub(super) async fn named(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
    name: &str,
    purpose: DemoUse,
) -> Result<Running> {
    let acting = looking(purpose);
    let id = ui::select_workspace(ctx, workspace, Fallback::Picker(&acting)).await?;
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
        None if ctx.paths.is_scoped() => {
            Some(ui::select_workspace(ctx, None, Fallback::OwnSpace).await?)
        }
        None => None,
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
