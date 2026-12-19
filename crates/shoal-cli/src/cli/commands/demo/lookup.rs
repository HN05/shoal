use anyhow::{Result, bail};

use crate::{
    cli::{
        context::Context,
        ui::{self, Fallback},
    },
    demos,
    model::Workspace,
};
use shoal_protocol::demos::{DemoUse, Running};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

pub(super) fn find(demos: Vec<Running>, name: &str, start_in: Option<Selector>) -> Result<Running> {
    let mut matching: Vec<_> = demos
        .into_iter()
        .filter(|demo| demo.launch.name == name)
        .collect();
    match matching.len() {
        0 => bail!(
            "demo {name} is not running; start it with {}",
            start_command(name, start_in)
        ),
        1 => Ok(matching.remove(0)),
        _ => bail!("several workspaces run a demo {name}; pass --workspace"),
    }
}

fn start_command(name: &str, workspace: Option<Selector>) -> String {
    match workspace {
        Some(workspace) => format!("shoal demo start {name} --workspace {workspace}"),
        None => format!("shoal demo start {name}"),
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

#[cfg(test)]
mod tests;
