//! The workspace `--copy` and `--checkpoint` start a new one from.
use crate::cli::ui::Acting;
use anyhow::Result;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    cli::{
        args::create::CopyArgs,
        context::Context,
        ui::{self, Fallback},
    },
    protocol::CopySource,
};
use shoal_protocol::space_names::SpaceSelector;

pub(super) struct Copied {
    pub source: CopySource,
    pub repository: RepositoryId,
}

/// What `args` copy; `None` when they ask for no copy. The workspace is the
/// one `--copy` selects, by number or ID, else the current one, else
/// one picked; only with `--checkpoint` may it be a removed one.
pub(super) async fn source(ctx: &Context, args: CopyArgs) -> Result<Option<Copied>> {
    if !args.is_set() {
        return Ok(None);
    }
    let checkpoint = args.checkpoint;
    let selector = ui::select_workspace(
        ctx,
        args.copy.flatten(),
        Fallback::CurrentDirectory(&copying(checkpoint)),
    )
    .await?;
    let source = CopySource {
        workspace: selector,
        checkpoint,
    };
    let origin = crate::client::workspaces::copy_origin(source)
        .send(&ctx.paths)
        .await?;
    let source = CopySource {
        workspace: SpaceSelector::id(&origin.workspace),
        checkpoint,
    };
    Ok(Some(Copied {
        source,
        repository: origin.repository,
    }))
}

/// The new space copies the workspace on this machine.
pub(super) fn copying(checkpoint: Option<CheckpointNumber>) -> Acting {
    Acting::here(move |workspace| {
        crate::client::workspaces::copy_origin(CopySource {
            workspace,
            checkpoint,
        })
    })
}
