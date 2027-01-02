mod restore;

use anyhow::Result;

use crate::cli::{
    args::sessions::{ResumeArgs, SessionsCommand},
    commands::{caffeinate, demo, pause, queue, restart, resume, sessions, triggers},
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
        SessionsCommand::Demo {
            command: Some(command),
            ..
        } => demo::run(ctx, command).await,
        SessionsCommand::Demo { command: None, .. } => {
            unreachable!("bare shoal demo prints the group's help")
        }
        SessionsCommand::Resume(args) => {
            // A queued restore's agent takes the slot of its entry.
            let ctx = match &args.queue_entry {
                Some(entry) => ctx.in_slot_of(entry.clone()),
                None => ctx,
            };
            resume_agents(&ctx.typed(&args), args).await
        }
        SessionsCommand::Restore(args) => restore::restore_spaces(&ctx.typed(&args), args).await,
        SessionsCommand::Restart(args) => {
            let ctx = ctx.typed(&args);
            let targets = ui::space_targets(&ctx, args.targets).await?;
            if args.cancel {
                return restart::cancel(&ctx, targets).await;
            }
            let restart = crate::model::AgentRestart {
                now: args.now,
                fresh: args.fresh,
                prompt: (args.prompt.as_deref())
                    .map(super::super::prompts::read)
                    .transpose()?,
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
        ran,
        opened_in,
        close_in,
    } = args;
    let resumable = async || resume::targets::resumable_ids(ctx).await;
    let targets = ui::space_targets_among(ctx, targets, resumable).await?;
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
        Some(entry) => {
            let place = resume::queued::Place {
                ran,
                opened_in,
                close_in,
            };
            resume::queued::start_entry(ctx, targets, execution, entry, place).await
        }
    }
}

/// None without any assignment, which keeps the permissions the agents were
/// given.
fn change(changes: &[PermissionChange]) -> Option<PermissionChange> {
    (!changes.is_empty()).then(|| PermissionChange::combined(changes))
}
