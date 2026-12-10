use crate::cli::args::changes::UnmergeArgs;
use crate::cli::ui::Acting;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;

use crate::{
    cli::{
        commands::operations,
        ui::{self, Fallback},
    },
    model::Unmerged,
    protocol::operations::OperationSpec,
};
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for UnmergeArgs {
    const PATH: &'static [&'static str] = &["unmerge"];
    const EFFECT: Effect = Effect::Action;
    type Output = shoal_protocol::model::Unmerged;
}

pub(in crate::cli::commands) async fn unmerge(
    ctx: &CommandContext<UnmergeArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace =
        ui::select_workspace(ctx, workspace, Fallback::CurrentDirectory(&unmerging())).await?;
    let spec = OperationSpec::Unmerge { workspace };
    let unmerged = operations::run(ctx, spec).await?;
    show_unmerged(ctx, unmerged)?;
    Ok(0)
}

fn show_unmerged(ctx: &CommandContext<UnmergeArgs>, unmerged: Unmerged) -> Result<()> {
    ctx.show(unmerged, |unmerged| {
        let (branch, default, commit) =
            (&unmerged.branch, &unmerged.default_branch, &unmerged.commit);
        match unmerged.replayed {
            0 => outln!("Moved {default} back to {commit}, before {branch} merged"),
            replayed => outln!(
                "Took {branch} out of {default} and replayed {replayed} later commit{} ({commit})",
                if replayed == 1 { "" } else { "s" }
            ),
        }
        if unmerged.branch_recreated {
            outln!("Recreated branch {branch} at {}", unmerged.source);
        }
    })
}

pub(super) fn unmerging() -> Acting {
    Acting::request(|workspace| {
        let spec = OperationSpec::Unmerge { workspace };
        crate::client::operations::start_request(spec, None)
    })
}
