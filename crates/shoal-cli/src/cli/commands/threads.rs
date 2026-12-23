use crate::cli::args::space_arg::SpaceArg;
use crate::cli::args::threads::{ThreadForwardArgs, ThreadInviteArgs, ThreadOpenArgs};
use crate::cli::ui::Acting;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
};
use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::threads::Thread;

use crate::{
    cli::{
        args::{
            BodyArgs,
            items::{ItemWord, RelationArgs},
            threads::{CodeArg, OutcomeData},
        },
        context::Context,
        ui::{self, Fallback},
    },
    client::threads,
};
use shoal_protocol::{
    code::NewCodeRef,
    item_numbers::ItemNumber,
    model::Relation,
    references::WrittenIn,
    reviews::Severity,
    space_names::SpaceSelector,
    threads::{OutcomeKind, Resolving, Side, ThreadKind, ThreadNumber, ThreadOpening},
};

mod listing;
mod posting;
mod render;
mod switching;

pub(super) use listing::{list, view};
pub(in crate::cli) use posting::{Posting, amend, post, post_in_chat, react};
pub(super) use render::details;
pub(in crate::cli) use render::summary;
pub(super) use switching::{Switch, add, remove, switch};

/// The daemon would take a process that cleared its scope token for the user.
fn refuse_workspace_processes(ctx: &Context) -> Result<()> {
    ensure!(
        ctx.paths.is_scoped() || !ctx.inherits_scope(),
        "workspace processes open, post in and resolve threads only with their scope token"
    );
    Ok(())
}

/// A session Shoal did not start names its own chat without a scope token.
async fn acting_space(ctx: &Context) -> Result<Option<SpaceSelector>> {
    refuse_workspace_processes(ctx)?;
    match super::alerts::in_own_space(ctx) {
        true => Ok(Some(super::alerts::own_space(ctx).await?)),
        false => Ok(None),
    }
}

pub(super) struct Opening {
    pub(super) name: String,
    pub(super) code: Vec<CodeArg>,
    pub(super) severity: Option<Severity>,
    pub(super) body: BodyArgs,
}

impl Opening {
    fn read(self) -> Result<ThreadOpening> {
        Ok(ThreadOpening {
            name: self.name,
            body: super::items::read_body(self.body)?,
            code: code_refs(self.code)?,
            severity: self.severity,
        })
    }
}

/// Without a kind, it joins the caller's pending review of that space.
impl LeafCommand for ThreadOpenArgs {
    const PATH: &'static [&'static str] = &["thread", "open"];
    const EFFECT: Effect = Effect::Action;
    type Output = Thread;
}

impl LeafCommand for ThreadForwardArgs {
    const PATH: &'static [&'static str] = &["thread", "forward"];
    const EFFECT: Effect = Effect::Action;
    type Output = Thread;
}

impl LeafCommand for ThreadInviteArgs {
    const PATH: &'static [&'static str] = &["thread", "invite"];
    const EFFECT: Effect = Effect::Action;
    type Output = Thread;
}

pub(super) async fn open(
    ctx: &CommandContext<ThreadOpenArgs>,
    given: Opening,
    kind: Option<ThreadKind>,
    space: Option<SpaceArg>,
) -> Result<i32> {
    let given = given.read()?;
    let from = acting_space(ctx).await?;
    let to = match space {
        None if from.is_some() => None,
        space => {
            let opening = opening(kind);
            let space = ui::maybe_space_of(ctx, space).await?;
            Some(ui::select_space(ctx, space, Fallback::Picker(&opening)).await?)
        }
    };
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let thread = threads::open(given, kind, to, from, written_in)
        .send(&ctx.paths)
        .await?;
    let number = thread.number;
    let holder = thread.party(Side::Holder);
    let review = (thread.finding.and_then(|finding| finding.review)).filter(|_| thread.held);
    let message = match (review, thread.posts.is_empty()) {
        (Some(review), _) => format!(
            "Thread {number} is a comment of your pending review {review} of {holder}, which it \
             reaches when you submit it with shoal review submit.",
            number = number.thread()
        ),
        (None, true) => format!(
            "Opened thread {number} with {holder}. Reply with shoal send {number} \"<text>\".",
            number = number.thread()
        ),
        (None, false) => format!(
            "Thread {number} opened with {holder}, with its opening post.",
            number = number.thread()
        ),
    };
    ctx.emit(&message, *thread)?;
    Ok(0)
}

fn code_refs(code: Vec<CodeArg>) -> Result<Vec<NewCodeRef>> {
    let here = std::env::current_dir().context("read the current directory")?;
    Ok((code.into_iter())
        .map(|code| NewCodeRef {
            path: here.join(code.path),
            lines: code.lines,
            contents: None,
        })
        .collect())
}

pub(super) async fn forward(
    ctx: &CommandContext<ThreadForwardArgs>,
    number: ThreadNumber,
    space: Option<SpaceSelector>,
    note: Option<String>,
    unlink: bool,
) -> Result<i32> {
    let from = acting_space(ctx).await?;
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let forwarded = threads::forward(&ctx.paths, number, space, note, unlink, from, written_in);
    let thread = forwarded.await?;
    let forward = (thread.posts.last()).context("the forward was not recorded")?;
    let side = forward.side.context("a forward comes from a side")?;
    ctx.emit(
        &format!(
            "Thread {} forwarded to {}, who {} it now.",
            thread.number.thread(),
            thread.party(side),
            match side {
                Side::Opener => "opens",
                Side::Holder => "holds",
            }
        ),
        thread.clone(),
    )?;
    Ok(0)
}

pub(super) async fn invite(
    ctx: &CommandContext<ThreadInviteArgs>,
    number: ThreadNumber,
    spaces: Vec<SpaceSelector>,
    note: Option<String>,
) -> Result<i32> {
    let from = acting_space(ctx).await?;
    let written_in = WrittenIn::Here(ui::current_directory()?);
    let thread = threads::invite(&ctx.paths, number, spaces, note, from, written_in).await?;
    let invite = (thread.posts.last()).context("the invite was not recorded")?;
    let invited: Vec<String> = invite.invited.iter().map(|party| party.label()).collect();
    ctx.emit(
        &format!(
            "Invited {} into thread {}.",
            invited.join(", "),
            thread.number.thread()
        ),
        thread.clone(),
    )?;
    Ok(0)
}

pub(super) async fn resolve<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    number: ThreadNumber,
    resolving: Resolving,
) -> Result<i32> {
    let from = acting_space(ctx).await?;
    let thread = threads::resolve(&ctx.paths, number, None, resolving, from).await?;
    let settled = match (&thread.resolution, &thread.settling) {
        (Some(resolution), _) => resolution.outcome.describe(),
        (None, Some(settling)) => format!(
            "waits for its reviewer or the user to agree to {}",
            settling.outcome.outcome().describe()
        ),
        (None, None) => "reopened".into(),
    };
    ctx.emit(
        &format!("Thread {} {settled}.", thread.number.thread()),
        thread,
    )?;
    Ok(0)
}

pub(super) fn resolving(
    outcome: Option<OutcomeKind>,
    data: OutcomeData,
    undo: bool,
) -> Result<Resolving> {
    if undo {
        return Ok(Resolving::default());
    }
    if outcome.is_none() {
        bail!(
            "specify an outcome such as answered, done or fixed. Use --undo to reopen the thread"
        );
    }
    Ok(Resolving {
        outcome,
        of: data.of,
        reason: data.reason,
        issue: data.issue.map(|issue| issue.to_string()),
    })
}

/// Whether `items` names a thread, which a space links as related.
pub(super) fn selects_thread(items: &RelationArgs) -> bool {
    let first = items.args.first().map(String::as_str).unwrap_or_default();
    matches!(first.parse(), Ok(ItemWord::Thread(_)))
}

pub(super) async fn link<C: Prints<Thread>>(
    ctx: &CommandContext<C>,
    items: RelationArgs,
    linked: bool,
) -> Result<i32> {
    refuse_workspace_processes(ctx)?;
    let number = linked_thread(items.args.clone(), linked)?;
    let space = ui::select_space(
        ctx,
        ui::maybe_space_of(ctx, items.space).await?,
        Fallback::OwnSpace,
    )
    .await?;
    let thread = match linked {
        true => threads::link(&ctx.paths, space, number).await?,
        false => threads::unlink(&ctx.paths, space, number).await?,
    };
    let message = match linked {
        true => format!(
            "Linked thread {number}. This space will receive new messages.",
            number = number.thread()
        ),
        false => format!("Unlinked thread {number}.", number = number.thread()),
    };
    ctx.emit(&message, thread)?;
    Ok(0)
}

fn linked_thread(args: Vec<String>, linked: bool) -> Result<ItemNumber> {
    let named = match args.as_slice() {
        [number] if !linked => number.parse()?,
        [number, _] => {
            let items = RelationArgs {
                args: args.clone(),
                space: None,
            };
            let (_, relation) = items.split()?;
            ensure!(
                relation == Relation::Related,
                "a thread is linked as related (got {relation})"
            );
            number.parse()?
        }
        _ => bail!("name the thread and its relation: link s3/t2 related"),
    };
    let ItemWord::Thread(number) = named else {
        bail!("name a thread, such as s3/t2");
    };
    number.resolve(None)
}

/// Its name and opener decide nothing of which spaces it reaches.
pub(super) fn opening(kind: Option<ThreadKind>) -> Acting {
    Acting::request(move |to| {
        threads::open(
            ThreadOpening::default(),
            kind,
            Some(to),
            None,
            WrittenIn::HERE,
        )
    })
}

#[cfg(test)]
mod tests;
