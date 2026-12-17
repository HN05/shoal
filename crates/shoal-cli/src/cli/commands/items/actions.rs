use anyhow::Result;

use super::{in_context, select_item_target};
use crate::{
    cli::{
        args::changes::{IssueEditArgs, ItemSelector},
        context::{CommandContext, Context},
        leaf::Prints,
        ui,
    },
    client::output::items::IssueEdited,
    forge::items::{
        action::{Action, Edit},
        dependency::BlockerChanges,
        item::Item,
        link::ItemKind,
        reference::ItemInput,
        sub_issue::SubIssueChanges,
    },
    protocol::RepoTarget,
};

pub(in crate::cli::commands) async fn act<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    selector: ItemSelector,
    kind: ItemKind,
    action: Action,
    outcome: &str,
) -> Result<i32> {
    action.validate(kind)?;
    let request = action.clone();
    let (target, item) = item_target(ctx, selector, move |target, item| {
        crate::client::items::act(target, kind, item, request.clone())
    })
    .await?;
    act_in(ctx, target, item, kind, action, outcome).await
}

/// What `shoal issue edit` changes of an issue.
pub(super) struct IssueChanges {
    pub edit: Edit,
    pub blockers: BlockerChanges,
    pub sub_issues: SubIssueChanges,
}

/// Apply the edit of `changes` to the issue `selector` names, unless it
/// changes nothing while `changes` changes its blockers or sub-issues,
/// then change those, and report each.
pub(super) async fn edit_issue(
    ctx: &CommandContext<IssueEditArgs>,
    selector: ItemSelector,
    changes: IssueChanges,
) -> Result<i32> {
    let kind = ItemKind::Issue;
    let IssueChanges {
        edit,
        blockers,
        sub_issues,
    } = changes;
    let related = !blockers.is_empty() || !sub_issues.is_empty();
    let action = (edit != Edit::default() || !related).then(|| Action::edit(edit));
    if let Some(action) = &action {
        action.validate(kind)?;
    }
    let requested = blockers.clone();
    let (target, item) = item_target(ctx, selector, move |target, item| {
        crate::client::items::edit_issue_blockers(target, item, requested.clone())
    })
    .await?;
    let mut edited = IssueEdited::default();
    if let Some(action) = action {
        let acted = crate::client::items::act(target.clone(), kind, item.clone(), action);
        edited.item = Some(acted.send(&ctx.paths).await?);
    }
    if !blockers.is_empty() {
        let changed =
            crate::client::items::edit_issue_blockers(target.clone(), item.clone(), blockers);
        edited.blockers = Some(changed.send(&ctx.paths).await?);
    }
    if !sub_issues.is_empty() {
        let changed = crate::client::items::edit_sub_issues(target, item, sub_issues);
        edited.sub_issues = Some(changed.send(&ctx.paths).await?);
    }
    ctx.emit(&edited.to_string(), edited)?;
    Ok(0)
}

pub(super) async fn item_target<R: crate::client::connection::Sendable>(
    ctx: &Context,
    selector: ItemSelector,
    request: impl Fn(RepoTarget, Option<ItemInput>) -> R + Send + Sync + 'static,
) -> Result<(RepoTarget, Option<ItemInput>)> {
    let item = ui::named_item(ctx, selector.item).await?;
    let acting = {
        let item = item.clone();
        in_context(move |target| request(target, item.clone()))
    };
    let space = ui::maybe_space_of(ctx, selector.space).await?;
    let target = select_item_target(ctx, space, selector.repo.name, item.as_ref(), &acting).await?;
    Ok((target, item))
}

pub(in crate::cli::commands) async fn act_in<C: Prints<Item>>(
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

pub(in crate::cli::commands) fn report<C: Prints<Item>>(
    ctx: &CommandContext<C>,
    item: Item,
    outcome: &str,
) -> Result<i32> {
    ctx.emit(&format!("{outcome}: {}", item.url), item)?;
    Ok(0)
}
