use anyhow::{Context as _, Result, ensure};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        Command,
        args::items::{ItemArgs, ItemWord, ItemsCommand, ViewArgs},
        context::Context,
        ui,
    },
    model::LinkedItem,
    refusal::{Reason, Refusal},
};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn view_command(ctx: &Context, space: Option<SpaceSelector>) -> Result<Command> {
    let space = space.context("select a space to view its issues and PRs")?;
    let (items, kind) = linked_items(ctx, &space).await?;
    ensure!(!items.is_empty(), "the {kind} links no issue or PR");
    // Workspace processes cannot open the browser.
    let browse = !ctx.inherits_scope();
    let (url, web) = ui::pick_linked(ctx, &items, browse)?;
    Ok(Command::Items(ItemsCommand::View(ViewArgs {
        items: ItemArgs {
            item: Some(ItemWord::from(url)),
            space: Some(space.into()),
        },
        repo: Default::default(),
        no_comments: false,
        check: None,
        job: None,
        layout: Default::default(),
        limit: None,
        after: None,
        more: Vec::new(),
        schema: false,
        web,
    })))
}

/// Only the items a space links in its own repository, the ones `shoal view`
/// reads for it. A chat without a repository links none.
async fn linked_items(
    ctx: &Context,
    space: &SpaceSelector,
) -> Result<(Vec<LinkedItem>, &'static str)> {
    let unknown = || Refusal::new(Reason::NotFound, format!("no space {space}"));
    let (links, path, kind) =
        match (crate::client::spaces::present_space(&ctx.paths, space, Question::Read).await?)
            .map(crate::model::Space::into_workspace)
        {
            Some(Ok(workspace)) => (
                workspace.links,
                workspace.repository.worktree.path,
                "workspace",
            ),
            Some(Err(chat)) if chat.repository_id().is_none() => {
                return Ok((Vec::new(), "chat"));
            }
            Some(Err(chat)) => {
                let repos = crate::client::repositories::list(&ctx.paths).await?;
                let checkout = (repos.into_iter())
                    .find(|repo| Some(&repo.id) == chat.repository_id())
                    .ok_or_else(unknown)?;
                (chat.links, checkout.path, "chat")
            }
            None => return Err(unknown().into()),
        };
    let items = links.items();
    if items.is_empty() {
        return Ok((items, kind));
    }
    let remote = crate::cli::checkouts::origin_url(&path)
        .await?
        .context("item lookup needs an origin remote")?;
    let items = (items.into_iter())
        .filter(|item| item.in_repository(&remote))
        .collect();
    Ok((items, kind))
}
