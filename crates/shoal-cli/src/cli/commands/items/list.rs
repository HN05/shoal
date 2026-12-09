//! `shoal pr ls` and `shoal issue ls`.
use crate::cli::{context::CommandContext, leaf::Prints};
use anyhow::Result;

use super::context::select_repo_context;

use crate::{
    cli::args::changes::ListArgs,
    forge::items::{
        item::{Item, ItemState},
        link::ItemKind,
        list::Search,
    },
};

pub(super) async fn list<C: Prints<Vec<Item>>>(
    ctx: &CommandContext<C>,
    kind: ItemKind,
    args: ListArgs,
) -> Result<i32> {
    let query = args.query.join(" ");
    let search = Search {
        state: args.state,
        labels: args.labels,
        author: args.author,
        text: (!query.is_empty()).then_some(query),
        matching: args.matching,
        limit: args.limit.into(),
    };
    // Refuse a bad filter before the picker asks for anything.
    search.check()?;
    let target = select_repo_context(ctx, args.repo).await?;
    let listed = crate::client::forge_reads::list_items(&ctx.paths, target, kind, search);
    let items = ctx.progress("Searching", listed).await?;
    ctx.show(items, |items| render_list(kind, items))?;
    Ok(0)
}

fn render_list(kind: ItemKind, items: &[Item]) {
    if items.is_empty() {
        match kind {
            ItemKind::Issue => outln!("No issues"),
            ItemKind::Pr => outln!("No PRs"),
        }
        return;
    }
    let width = items
        .iter()
        .map(|item| selector(item).len())
        .max()
        .unwrap_or(0);
    for item in items {
        outln!("{}", item_line(item, width));
    }
}

fn item_line(item: &Item, width: usize) -> String {
    let state = match &item.pr {
        Some(pr) if pr.draft && item.state == ItemState::Open => "draft",
        _ => item.state.as_str(),
    };
    let number = selector(item);
    let mut line = format!("{number:<width$}  {state:<6}  {}", item.title);
    if !item.labels.is_empty() {
        line += &format!("  [{}]", item.labels.join(", "));
    }
    for assignee in &item.assignees {
        line += &format!("  @{assignee}");
    }
    line
}

#[cfg(test)]
mod tests;

/// The item's selector in its repository, such as `pr12`.
fn selector(item: &Item) -> String {
    let number = crate::forge::items::reference::ItemInput::Number(item.number);
    shoal_protocol::entities::item_text(item.kind.into(), &number)
}
