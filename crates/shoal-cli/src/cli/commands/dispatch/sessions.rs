use anyhow::Result;

use crate::cli::{
    args::{
        SpaceTargets,
        sessions::{RestoreArgs, ResumeArgs, SessionsCommand},
    },
    commands::{caffeinate, demo, pause, queue, restart, restore, resume, sessions, triggers},
    context::{CommandContext, Context},
    ui,
};
use crate::config::permissions::PermissionChange;
use shoal_protocol::hub::MachineSelector;

pub(in crate::cli::commands) async fn run(ctx: Context, command: SessionsCommand) -> Result<i32> {
    match command {
        SessionsCommand::Attach(args) => match args.resume {
            Some(again) => sessions::attach_again(&ctx, again).await,
            None => {
                let ctx = ctx.typed(&args);
                let target = ui::given_space(&ctx, args.target, args.by_item).await?;
                sessions::attach(&ctx, target, args.session).await
            }
        },
        SessionsCommand::Demo(args) => demo::run(ctx, args).await,
        SessionsCommand::Resume(args) => {
            // A queued restore's agent takes the slot of its entry.
            let ctx = match &args.queue_entry {
                Some(entry) => ctx.in_slot_of(entry.clone()),
                None => ctx,
            };
            resume_agents(&ctx.typed(&args), args).await
        }
        SessionsCommand::Restore(args) => restore_spaces(&ctx.typed(&args), args).await,
        SessionsCommand::Restart(args) => {
            let ctx = ctx.typed(&args);
            let targets = ui::space_targets(&ctx, args.targets).await?;
            if args.cancel {
                return restart::cancel(&ctx, targets).await;
            }
            let restart = crate::model::AgentRestart {
                wait: args.wait,
                sequential: args.sequential,
                in_place: args.in_place,
                change: change(&args.permissions),
            };
            restart::run(&ctx, targets, args.agent, restart).await
        }
        SessionsCommand::Queue(args) => queue::run(ctx, args).await,
        SessionsCommand::Trigger { command } => triggers::run(ctx, command).await,
        SessionsCommand::Pause(args) => {
            let machine = args.machine.clone().and_then(MachineSelector::named);
            pause::pause(&ctx.typed(&args), machine).await
        }
        SessionsCommand::Unpause(args) => {
            let machine = args.machine.clone().and_then(MachineSelector::named);
            pause::unpause(&ctx.typed(&args), machine).await
        }
        SessionsCommand::Caffeinate(args) => caffeinate::run(&ctx.typed(&args), args).await,
    }
}

async fn resume_agents(ctx: &CommandContext<ResumeArgs>, args: ResumeArgs) -> Result<i32> {
    let ResumeArgs {
        targets,
        execution,
        now,
        focus,
        permissions,
        queue_entry,
        opened_in,
        close_in,
    } = args;
    let resumable = async || resume::targets::resumable_ids(ctx).await;
    let targets = ui::space_targets_among(ctx, targets, resumable).await?;
    if let Some(host) = opened_in {
        resume::queued::record_place(ctx, host, &targets).await;
    }
    if let Some(host) = close_in {
        resume::queued::close_place_when_done(ctx, host, &targets).await;
    }
    match queue_entry {
        None => {
            let options = resume::Options {
                execution,
                now,
                focus,
                change: change(&permissions),
            };
            resume::run(ctx, targets, options).await
        }
        Some(entry) => resume::queued::start_entry(ctx, targets, execution, entry).await,
    }
}

async fn restore_spaces(ctx: &CommandContext<RestoreArgs>, args: RestoreArgs) -> Result<i32> {
    let RestoreArgs {
        space,
        by_item,
        all,
        machines,
        import,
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
    if !import.from.is_empty() {
        let options = restore::import::ImportOptions {
            sessions: import.sessions(),
            repository: import.repository,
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
        (None, false, true) => restore::Action::Reopen { resume: None },
        (None, false, false) => {
            let options = resume::Options {
                execution: None,
                now,
                focus,
                change: change(&permissions),
            };
            restore::Action::Reopen {
                resume: Some(options),
            }
        }
    };
    restore::run(ctx, space, action).await
}

/// None without any assignment, which keeps the permissions the agents were
/// given.
fn change(changes: &[PermissionChange]) -> Option<PermissionChange> {
    (!changes.is_empty()).then(|| PermissionChange::combined(changes))
}
