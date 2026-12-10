use anyhow::Result;

use crate::client::output::items::{IssueEdited, ItemOpened, Reverted};
use crate::{
    cli::{
        args::changes::{
            IssueCloseArgs, IssueCommand, IssueCommentArgs, IssueEditArgs, IssueLsArgs,
            IssueOpenArgs, IssueReactArgs, IssueReopenArgs, ItemSelector, PrCloseArgs, PrCommand,
            PrCommentArgs, PrEditArgs, PrLsArgs, PrOpenArgs, PrReactArgs, PrReopenArgs,
            PrReplyArgs, PrResolveArgs, PrRevertArgs, PrReviewArgs, PrReviewersArgs,
            PrUnresolveArgs, PrUpdateArgs,
        },
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand, Prints},
        ui,
    },
    forge::items::{
        action::{Action, Edit},
        create::NewIssue,
        dependency::BlockerChanges,
        item::Item,
        link::ItemKind,
        reference::ItemInput,
    },
    protocol::RepoTarget,
};

pub(super) mod content;
mod context;
mod list;
mod open;
mod react;
mod revert;
mod review;
mod reviewers;
mod thread;

use self::{
    content::{comment, edit_fields, pr_edit, read_content},
    list::list,
    open::{open_issue, open_pr, pull_options},
    react::react,
    thread::{reply, resolve, thread},
};
pub(crate) use content::read_body;
pub(super) use context::{
    current_context, in_context, named_repository, select_item_target, select_repo_context,
};
pub(super) use open::{opening_issue, opening_pull};
pub(super) use revert::reverting;

impl LeafCommand for PrLsArgs {
    const PATH: &'static [&'static str] = &["pr", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Item>;
}

impl LeafCommand for PrOpenArgs {
    const PATH: &'static [&'static str] = &["pr", "open"];
    const EFFECT: Effect = Effect::Action;
    type Output = ItemOpened;
}

impl LeafCommand for PrRevertArgs {
    const PATH: &'static [&'static str] = &["pr", "revert"];
    const EFFECT: Effect = Effect::Action;
    type Output = Reverted;
}

impl LeafCommand for PrEditArgs {
    const PATH: &'static [&'static str] = &["pr", "edit"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrReviewersArgs {
    const PATH: &'static [&'static str] = &["pr", "reviewers"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<crate::forge::items::review::reviewers::Reviewer>;
}

impl LeafCommand for PrCommentArgs {
    const PATH: &'static [&'static str] = &["pr", "comment"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrReviewArgs {
    const PATH: &'static [&'static str] = &["pr", "review"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrReactArgs {
    const PATH: &'static [&'static str] = &["pr", "react"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrReplyArgs {
    const PATH: &'static [&'static str] = &["pr", "reply"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrResolveArgs {
    const PATH: &'static [&'static str] = &["pr", "resolve"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrUnresolveArgs {
    const PATH: &'static [&'static str] = &["pr", "unresolve"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrCloseArgs {
    const PATH: &'static [&'static str] = &["pr", "close"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrReopenArgs {
    const PATH: &'static [&'static str] = &["pr", "reopen"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for PrUpdateArgs {
    const PATH: &'static [&'static str] = &["pr", "update"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for IssueLsArgs {
    const PATH: &'static [&'static str] = &["issue", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Item>;
}

impl LeafCommand for IssueOpenArgs {
    const PATH: &'static [&'static str] = &["issue", "open"];
    const EFFECT: Effect = Effect::Action;
    type Output = ItemOpened;
}

impl LeafCommand for IssueEditArgs {
    const PATH: &'static [&'static str] = &["issue", "edit"];
    const EFFECT: Effect = Effect::Action;
    type Output = IssueEdited;
}

impl LeafCommand for IssueCommentArgs {
    const PATH: &'static [&'static str] = &["issue", "comment"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for IssueReactArgs {
    const PATH: &'static [&'static str] = &["issue", "react"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for IssueCloseArgs {
    const PATH: &'static [&'static str] = &["issue", "close"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

impl LeafCommand for IssueReopenArgs {
    const PATH: &'static [&'static str] = &["issue", "reopen"];
    const EFFECT: Effect = Effect::Action;
    type Output = Item;
}

pub(super) async fn pr(ctx: Context, command: PrCommand) -> Result<i32> {
    let pr = ItemKind::Pr;
    match command {
        PrCommand::Ls(args) => list(&ctx.typed(&args), pr, args.list).await,
        PrCommand::Open(args) => {
            let ctx = ctx.typed(&args);
            // Before a picker asks which space an issue or PR selects.
            let options = pull_options(args.pull)?;
            let workspace = ui::maybe_space_of(&ctx, args.workspace).await?;
            open_pr(&ctx, workspace, options).await
        }
        PrCommand::Revert(args) => revert::revert(&ctx.typed(&args), args.item, args.revert).await,
        PrCommand::Edit(args) => {
            let ctx = ctx.typed(&args);
            act(
                &ctx,
                args.item,
                pr,
                Action::edit(pr_edit(args.edit)?),
                "PR updated",
            )
            .await
        }
        PrCommand::Reviewers(args) => reviewers::reviewers(&ctx.typed(&args), &args.item).await,
        PrCommand::Comment(args) => {
            let ctx = ctx.typed(&args);
            let (action, outcome) = comment(args.body, args.files, args.edit, "Commented on PR")?;
            act(&ctx, args.item, pr, action, outcome).await
        }
        PrCommand::Review(args) => {
            let ctx = ctx.typed(&args);
            let (action, outcome) = review::review(args.review)?;
            act(&ctx, args.item, pr, action, outcome).await
        }
        PrCommand::React(args) => {
            let ctx = ctx.typed(&args);
            let (action, outcome) = react(args.reaction);
            act(&ctx, args.item, pr, action, outcome).await
        }
        PrCommand::Reply(args) => {
            let ctx = ctx.typed(&args);
            let action = reply(args.comment, args.body)?;
            act(&ctx, args.item, pr, action, "Replied in thread").await
        }
        PrCommand::Resolve(args) => {
            let ctx = ctx.typed(&args);
            let (mut item, yes) = (args.item, args.confirmation.yes);
            let action = resolve(&ctx, &mut item, args.comment, args.body, yes).await?;
            act(&ctx, item, pr, action, "Thread resolved").await
        }
        PrCommand::Unresolve(args) => {
            let ctx = ctx.typed(&args);
            let action = thread(args.comment, None, Some(false));
            act(&ctx, args.item, pr, action, "Thread unresolved").await
        }
        PrCommand::Close(args) => {
            act(&ctx.typed(&args), args.item, pr, Action::Close, "PR closed").await
        }
        PrCommand::Reopen(args) => {
            act(
                &ctx.typed(&args),
                args.item,
                pr,
                Action::Reopen,
                "PR reopened",
            )
            .await
        }
        PrCommand::Update(args) => {
            let ctx = ctx.typed(&args);
            let action = Action::Update {
                method: args.method,
            };
            act(&ctx, args.item, pr, action, "PR branch updated").await
        }
    }
}

pub(super) async fn issue(ctx: Context, command: IssueCommand) -> Result<i32> {
    let issue = ItemKind::Issue;
    match command {
        IssueCommand::Ls(args) => list(&ctx.typed(&args), issue, args.list).await,
        IssueCommand::Open(args) => {
            let ctx = ctx.typed(&args);
            let (body, attachments) = read_content(args.body, args.files)?;
            let new = NewIssue {
                title: args.title,
                body: body.unwrap_or_default(),
                labels: args.labels,
                assignees: args.assignees,
                milestone: args.milestone,
                attachments,
            };
            let blockers = args.blockers;
            open_issue(&ctx, args.space, new, args.repo, args.link, blockers).await
        }
        IssueCommand::Edit(args) => {
            let ctx = ctx.typed(&args);
            let changes = BlockerChanges {
                add: args.add_blocker,
                remove: args.remove_blocker,
            };
            edit_issue(&ctx, args.item, edit_fields(args.edit)?, changes).await
        }
        IssueCommand::Comment(args) => {
            let ctx = ctx.typed(&args);
            let commented = "Commented on issue";
            let (action, outcome) = comment(args.body, args.files, args.edit, commented)?;
            act(&ctx, args.item, issue, action, outcome).await
        }
        IssueCommand::React(args) => {
            let ctx = ctx.typed(&args);
            let (action, outcome) = react(args.reaction);
            act(&ctx, args.item, issue, action, outcome).await
        }
        IssueCommand::Close(args) => {
            act(
                &ctx.typed(&args),
                args.item,
                issue,
                Action::Close,
                "Issue closed",
            )
            .await
        }
        IssueCommand::Reopen(args) => {
            act(
                &ctx.typed(&args),
                args.item,
                issue,
                Action::Reopen,
                "Issue reopened",
            )
            .await
        }
    }
}

async fn act<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    selector: ItemSelector,
    kind: ItemKind,
    action: Action,
    outcome: &str,
) -> Result<i32> {
    action.validate(kind)?;
    let acting = {
        let (item, action) = (selector.item.clone(), action.clone());
        in_context(move |target| {
            crate::client::items::act(target, kind, item.clone(), action.clone())
        })
    };
    let target = item_target(ctx, &selector, &acting).await?;
    act_in(ctx, target, selector.item, kind, action, outcome).await
}

/// Apply `edit` to the issue `selector` names, unless it changes nothing
/// while `changes` changes its blockers, then change those, and report
/// both.
async fn edit_issue(
    ctx: &CommandContext<IssueEditArgs>,
    selector: ItemSelector,
    edit: Edit,
    changes: BlockerChanges,
) -> Result<i32> {
    let kind = ItemKind::Issue;
    let action = (edit != Edit::default() || changes.is_empty()).then(|| Action::edit(edit));
    if let Some(action) = &action {
        action.validate(kind)?;
    }
    let acting = {
        let (item, changes) = (selector.item.clone(), changes.clone());
        in_context(move |target| {
            crate::client::items::edit_issue_blockers(target, item.clone(), changes.clone())
        })
    };
    let target = item_target(ctx, &selector, &acting).await?;
    let mut edited = IssueEdited::default();
    if let Some(action) = action {
        let acted = crate::client::items::act(target.clone(), kind, selector.item.clone(), action);
        edited.item = Some(acted.send(&ctx.paths).await?);
    }
    if !changes.is_empty() {
        let changed = crate::client::items::edit_issue_blockers(target, selector.item, changes);
        edited.blockers = Some(changed.send(&ctx.paths).await?);
    }
    ctx.emit(&edited.to_string(), edited)?;
    Ok(0)
}

async fn item_target(
    ctx: &Context,
    selector: &ItemSelector,
    acting: &crate::cli::ui::Acting,
) -> Result<RepoTarget> {
    let space = ui::maybe_space_of(ctx, selector.space.clone()).await?;
    let repo = selector.repo.name.clone();
    select_item_target(ctx, space, repo, selector.item.as_ref(), acting).await
}

pub(super) async fn act_in<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    target: RepoTarget,
    item: Option<ItemInput>,
    kind: ItemKind,
    action: Action,
    outcome: &str,
) -> Result<i32> {
    let item = (crate::client::items::act(target, kind, item, action))
        .send(&ctx.paths)
        .await?;
    report(ctx, item, outcome)
}

pub(super) fn report<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    item: Item,
    outcome: &str,
) -> Result<i32> {
    ctx.emit(&format!("{outcome}: {}", item.url), item)?;
    Ok(0)
}
