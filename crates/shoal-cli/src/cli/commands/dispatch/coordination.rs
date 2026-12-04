use anyhow::{Context as _, Result};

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
    ui,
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
                let ctx = ctx.typed(&args);
                let space = ui::given_space(&ctx, args.space, args.by_item).await?;
                alerts::withdraw(&ctx, args.id, None, space).await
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
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            sleep::run(&ctx, space, sleep, timer).await
        }
        CoordinationCommand::Priority(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            priority::run(&ctx, space, args.priority).await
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
        by_item,
        all,
        repository,
        post,
    } = args;
    let space = by_item.or(space)?;
    let given = send::Given {
        body_file: body_file.is_some(),
        in_chat,
        attached: !attach.is_empty(),
        recipients: space.is_some() || all || repository.is_some(),
    };
    // Before a picker asks which space an issue or PR selects.
    let sending = send::sending(args, &post, given)?;
    let recipients = match repository {
        Some(repository) => send::Recipients::Repository(repository),
        None if all => send::Recipients::All,
        None => send::Recipients::Space(space),
    };
    match sending {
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
        None => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            changes::list(&ctx, args.thread, space).await
        }
        Some(ChangeCommand::Claim(claim)) => {
            let ctx = ctx.typed(&claim);
            let space = ui::given_space(&ctx, claim.space, claim.by_item).await?;
            changes::claim(&ctx, claim.changes, claim.thread, space).await
        }
        Some(ChangeCommand::Unclaim(unclaim)) => {
            let ctx = ctx.typed(&unclaim);
            let space = ui::given_space(&ctx, unclaim.space, unclaim.by_item).await?;
            changes::unclaim(&ctx, unclaim.changes, space).await
        }
    }
}

async fn files_args(ctx: Context, mut args: FilesArgs) -> Result<i32> {
    match args.command.take() {
        Some(FilesCommand::Add(add)) => {
            let ctx = ctx.typed(&add);
            let space = add.by_item.or(add.space)?;
            match add.from {
                Some(from) => {
                    // Both are looked up and checked before a picker opens for either.
                    let both = [Some(from), space].into_iter().flatten().collect();
                    let mut both = ui::look_up_each(&ctx, both).await?.into_iter();
                    let from = both.next().context("files add --from names a space")?;
                    let space = both.next();
                    files::add_from(&ctx, from, space, add.files, add.ids).await
                }
                None => files::add(&ctx, space, add.files).await,
            }
        }
        Some(FilesCommand::Cp(cp)) => {
            let ctx = ctx.typed(&cp);
            let selection = files::Selection {
                names: cp.files,
                ids: cp.ids,
            };
            let space = ui::space_of(&ctx, cp.space).await?;
            files::copy(&ctx, space, selection, cp.dir, cp.force).await
        }
        Some(FilesCommand::Rm(rm)) => {
            let ctx = ctx.typed(&rm);
            let filter = crate::cli::args::SpaceFilter {
                space: ui::given_space(&ctx, rm.space, rm.by_item).await?,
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
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            files::list(&ctx, space, listing).await
        }
    }
}

async fn done(ctx: Context, args: DoneArgs) -> Result<i32> {
    let ctx = ctx.typed(&args);
    if args.undo {
        let space = ui::given_space(&ctx, args.space, args.by_item).await?;
        return spaces::undone(&ctx, space).await;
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
    let space = ui::given_space(&ctx, args.space, args.by_item).await?;
    spaces::done(&ctx, space, done).await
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
            let space = args.by_item.or(args.space)?;
            threads::open(&ctx, opening, args.kind, space).await
        }
        ThreadCommand::Forward(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            threads::forward(&ctx, args.thread, space, args.note, args.unlink).await
        }
        ThreadCommand::Resolve(args) => {
            let ctx = ctx.typed(&args);
            let resolving = threads::resolving(args.outcome, args.data, args.undo)?;
            threads::resolve(&ctx, args.thread, resolving).await
        }
        ThreadCommand::List(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            threads::list(&ctx, space, args.state, args.print).await
        }
        ThreadCommand::Switch(args) => {
            let ctx = ctx.typed(&args);
            let switch = match (args.thread, args.none) {
                (Some(thread), _) => threads::Switch::To(Some(thread)),
                (None, true) => threads::Switch::To(None),
                (None, false) => threads::Switch::Show,
            };
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            threads::switch(&ctx, switch, space).await
        }
        ThreadCommand::Add(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            threads::add(&ctx, args.thread, args.changes, space).await
        }
        ThreadCommand::Remove(args) => {
            let ctx = ctx.typed(&args);
            let space = ui::given_space(&ctx, args.space, args.by_item).await?;
            threads::remove(&ctx, args.thread, args.changes, space).await
        }
    }
}
