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
    },
    protocol::RepoTarget,
};

pub(super) async fn act<C: Prints<Item>>(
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
pub(super) async fn edit_issue(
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

pub(super) async fn item_target(
    ctx: &Context,
    selector: &ItemSelector,
    acting: &crate::cli::ui::Acting,
) -> Result<RepoTarget> {
    let space = ui::maybe_space_of(ctx, selector.space.clone()).await?;
    let repo = selector.repo.name.clone();
    select_item_target(ctx, space, repo, selector.item.as_ref(), acting).await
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
