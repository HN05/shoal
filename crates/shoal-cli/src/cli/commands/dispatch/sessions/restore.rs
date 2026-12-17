use crate::cli::{
    args::{SpaceTargets, sessions::RestoreArgs},
    commands::{restore, resume},
    context::CommandContext,
    ui,
};
use anyhow::Result;

pub(super) async fn restore_spaces(
    ctx: &CommandContext<RestoreArgs>,
    mut args: RestoreArgs,
) -> Result<i32> {
    let (space, worktrees) = restore::worktrees::split(std::mem::take(&mut args.space));
    if !worktrees.is_empty() {
        restore::worktrees::ensure_alone(&args, &space, &worktrees)?;
        return restore::worktrees::restore(ctx, worktrees).await;
    }
    let RestoreArgs {
        space: _,
        by_item,
        all,
        machines,
        import,
        parent,
        checkpoint,
        discard_agent,
        execution,
        no_resume,
        now,
        focus,
        permissions,
    } = args;
    let space = match discard_agent {
        // Its picker offers what resume's does.
        true => {
            let discardable = async || resume::targets::resumable_ids(ctx).await;
            ui::given_spaces_among(ctx, space, by_item, discardable).await?
        }
        false => ui::given_spaces(ctx, space, by_item).await?,
    };
    let parent = match parent {
        Some(named) => Some(ui::named_current(ctx, named).await?),
        None => None,
    };
    if !import.from.is_empty() {
        let options = restore::import::ImportOptions {
            sessions: import.sessions(),
            repository: import.repository,
            parent,
            restore: !no_resume,
        };
        return restore::import::import(ctx, import.from, options).await;
    }
    let action = match (checkpoint, discard_agent, no_resume) {
        (Some(checkpoint), ..) => restore::Action::Checkpoint(checkpoint),
        (None, true, _) => {
            let targets = SpaceTargets {
                space,
                all,
                machines,
            };
            return restore::discard(ctx, targets, execution).await;
        }
        (None, false, true) => restore::Action::Reopen {
            parent,
            resume: None,
        },
        (None, false, false) => {
            let options = resume::Options {
                execution: None,
                now,
                focus,
                change: super::change(&permissions),
            };
            restore::Action::Reopen {
                parent,
                resume: Some(options),
            }
        }
    };
    restore::run(ctx, space, action).await
}
