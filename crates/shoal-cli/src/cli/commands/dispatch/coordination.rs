use anyhow::Result;

use crate::cli::{
    args::{
        coordination::{
            AlertCommand, ChangeCommand, ChangesArgs, CoordinationCommand, DoneArgs, FilesArgs,
            FilesCommand, SendArgs,
        },
        threads::ThreadCommand,
    },
    commands::{alerts, changes, files, priority, progress, send, sleep, spaces, threads},
    context::Context,
};

pub(in crate::cli::commands) async fn run(
    ctx: Context,
    command: CoordinationCommand,
) -> Result<i32> {
    match command {
        CoordinationCommand::Send(args) => send_args(ctx, args).await,
        CoordinationCommand::Thread { command } => thread(ctx, command).await,
        CoordinationCommand::Changes(args) => changes_args(ctx, args).await,
        CoordinationCommand::Alert { command } => match command {
            AlertCommand::List(args) => alerts::list(&ctx.typed(&args), args).await,
            AlertCommand::Withdraw(args) => {
                alerts::withdraw(&ctx.typed(&args), args.id, None, args.space).await
            }
            AlertCommand::Clear(args) => alerts::clear(&ctx.typed(&args)).await,
        },
        CoordinationCommand::Files(args) => files_args(ctx, args).await,
        CoordinationCommand::Progress(args) => {
            let ctx = ctx.typed(&args);
            let blocker = progress::BlockerFlags {
                add: args.add_blocker,
                reason: args.reason,
                issue: args.issue,
                remove: args.remove_blocker,
                step: args.step,
            };
            progress::run(&ctx, args.space, args.status, args.steps, blocker).await
        }
        CoordinationCommand::Sleep(args) => {
            let ctx = ctx.typed(&args);
            let sleep = match (args.undo, args.permanent) {
                (true, _) => None,
                (false, true) => Some(crate::state::Sleep::Permanent),
                (false, false) => Some(crate::state::Sleep::Turn),
            };
            let now = crate::time::UnixTime::now();
            let timer = sleep::timer(&args.timer, &args.message, now);
            sleep::run(&ctx, args.space, sleep, timer).await
        }
        CoordinationCommand::Priority(args) => {
            priority::run(&ctx.typed(&args), args.space, args.priority).await
        }
        CoordinationCommand::Done(args) => done(ctx, args).await,
    }
}

async fn send_args(ctx: Context, args: SendArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    let SendArgs {
        args,
        body_file,
        in_chat,
        attach,
        space,
        all,
        repository,
        post,
    } = args;
    let given = send::Given {
        body_file: body_file.is_some(),
        in_chat,
        attached: !attach.is_empty(),
        recipients: space.is_some() || all || repository.is_some(),
    };
    let recipients = match repository {
        Some(repository) => send::Recipients::Repository(repository),
        None if all => send::Recipients::All,
        None => send::Recipients::Space(space),
    };
    match send::sending(args, &post, given)? {
        send::Sending::Alert(message) => {
            send::send(&ctx, recipients, message, body_file, attach).await
        }
        send::Sending::AlertInChat => send::send_in_chat(&ctx, recipients, attach).await,
        send::Sending::PostInChat(thread) => threads::post_in_chat(&ctx, thread).await,
        send::Sending::Post { thread, text } => {
            let posting = threads::Posting {
                thread,
                text,
                body_file,
                attach,
                options: *post,
            };
            threads::post(&ctx, posting).await
        }
    }
}

async fn changes_args(ctx: Context, mut args: ChangesArgs) -> Result<i32> {
    match args.command.take() {
        None => changes::list(&ctx.typed(&args), args.thread, args.space).await,
        Some(ChangeCommand::Claim(claim)) => {
            let ctx = ctx.typed(&claim);
            changes::claim(&ctx, claim.changes, claim.thread, claim.space).await
        }
        Some(ChangeCommand::Unclaim(unclaim)) => {
            let ctx = ctx.typed(&unclaim);
            changes::unclaim(&ctx, unclaim.changes, unclaim.space).await
        }
    }
}

async fn files_args(ctx: Context, mut args: FilesArgs) -> Result<i32> {
    match args.command.take() {
        Some(FilesCommand::Add(add)) => {
            let ctx = ctx.typed(&add);
            match add.from {
                Some(from) => files::add_from(&ctx, from, add.space, add.files, add.ids).await,
                None => files::add(&ctx, add.space, add.files).await,
            }
        }
        Some(FilesCommand::Cp(cp)) => {
            let ctx = ctx.typed(&cp);
            let selection = files::Selection {
                names: cp.files,
                ids: cp.ids,
            };
            files::copy(&ctx, cp.space, selection, cp.dir, cp.force).await
        }
        Some(FilesCommand::Rm(rm)) => {
            let ctx = ctx.typed(&rm);
            let filter = crate::cli::args::SpaceFilter {
                space: rm.space,
                all: rm.all,
            };
            files::remove(&ctx, filter, rm.files, vec![], rm.confirmation.yes).await
        }
        None => {
            let listing = match (args.path, args.print) {
                (true, _) => files::Listing::Paths,
                (false, true) => files::Listing::Print,
                (false, false) => files::Listing::Menu,
            };
            files::list(&ctx.typed(&args), args.space, listing).await
        }
    }
}

async fn done(ctx: Context, args: DoneArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    if args.undo {
        return spaces::undone(&ctx, args.space).await;
    }
    let done = shoal_protocol::assignments::Done {
        cleanup: args.cleanup,
        integrated: args.integrated,
        keep_demos: args.keep_demos,
        results: send::attachments(&args.attach)?,
        summary: args.summary,
    };
    // Before anything is picked or stopped.
    done.check()?;
    spaces::done(&ctx, args.space, done).await
}

async fn thread(ctx: Context, command: ThreadCommand) -> Result<i32> {
    match command {
        ThreadCommand::Open(args) => {
            let ctx = ctx.typed(&args);
            let opening = threads::Opening {
                name: args.name,
                code: args.code,
                severity: args.severity,
                body: args.body,
            };
            threads::open(&ctx, opening, args.kind, args.space).await
        }
        ThreadCommand::Forward(args) => {
            let ctx = ctx.typed(&args);
            threads::forward(&ctx, args.thread, args.space, args.note, args.unlink).await
        }
        ThreadCommand::Resolve(args) => {
            let ctx = ctx.typed(&args);
            let resolving = threads::resolving(args.outcome, args.data, args.undo)?;
            threads::resolve(&ctx, args.thread, resolving).await
        }
        ThreadCommand::List(args) => {
            let ctx = ctx.typed(&args);
            threads::list(&ctx, args.space, args.state, args.print).await
        }
        ThreadCommand::Switch(args) => {
            let ctx = ctx.typed(&args);
            let switch = match (args.thread, args.none) {
                (Some(thread), _) => threads::Switch::To(Some(thread)),
                (None, true) => threads::Switch::To(None),
                (None, false) => threads::Switch::Show,
            };
            threads::switch(&ctx, switch, args.space).await
        }
        ThreadCommand::Add(args) => {
            let ctx = ctx.typed(&args);
            threads::add(&ctx, args.thread, args.changes, args.space).await
        }
        ThreadCommand::Remove(args) => {
            let ctx = ctx.typed(&args);
            threads::remove(&ctx, args.thread, args.changes, args.space).await
        }
    }
}
