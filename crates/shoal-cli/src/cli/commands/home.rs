use anyhow::Result;
use shoal_protocol::space_names::SpaceSelector;
use shoal_workers::hosting::Opening;

use crate::{
    cli::{
        args::workspace::HomeArgs,
        context::Context,
        leaf::{Effect, LeafCommand},
        ui,
    },
    client::output::Text,
};

/// The shell shows in this terminal or comes forward in Home.
impl LeafCommand for HomeArgs {
    const PATH: &'static [&'static str] = &["home"];
    const EFFECT: Effect = Effect::Read;
    type Output = Text;
}

pub(in crate::cli::commands) fn opening(window: bool, split: bool) -> Opening {
    match (window, split) {
        (_, true) => Opening::Split,
        (true, false) => Opening::Window,
        (false, false) => Opening::Reuse,
    }
}

pub(in crate::cli::commands) async fn home(
    ctx: &Context,
    workspace: Option<SpaceSelector>,
    opening: Opening,
) -> Result<i32> {
    let acting = super::cd::entering();
    let workspace = ui::select_worktree(ctx, workspace, &acting, Some("Open a shell")).await?;
    let inspected = crate::client::workspaces::inspect(workspace);
    let workspace = inspected.send(&ctx.paths).await?.workspace;
    shoal_workers::hosting::open_from_home(ctx.caller(), &workspace, opening).await?;
    Ok(0)
}
