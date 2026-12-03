//! `shoal list --print`.
use crate::cli::{args::space::ListArgs, context::CommandContext, leaf::LeafCommand};
use anyhow::Result;
use shoal_protocol::hub::directory::{HubView, Listed};

use crate::cli::{
    commands::{listing, queued_agents},
    context::Context,
    everywhere,
    output::{self, Palette},
    ui,
};
use crate::client::output::spaces::ListedSpace;
use crate::model::{HiddenSpaces, Space, SpaceKind, Spaces, Workspace};

impl LeafCommand for ListArgs {
    const PATH: &'static [&'static str] = &["list"];
    type Output = Vec<ListedSpace>;
}

pub(in crate::cli::commands) async fn list(
    ctx: &CommandContext<ListArgs>,
    filter: &listing::ListFilter,
    chats: bool,
    hidden: HiddenSpaces,
) -> Result<i32> {
    let everywhere = everywhere::spaces(ctx, hidden).await?;
    let ((workspaces, without_worktree), view) =
        (shown_here(everywhere.here, hidden), everywhere.elsewhere);
    let kept_chats = kept_chats(without_worktree, filter);
    let (workspaces, statuses) = match chats {
        true => (Vec::new(), ui::Statuses::default()),
        false => kept_workspaces(ctx, workspaces, filter).await?,
    };
    let elsewhere = kept_elsewhere(view.as_ref(), filter, chats, hidden);
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let listing = ui::Listing {
        workspaces: &workspaces,
        chats: &kept_chats,
        elsewhere: (view.as_ref()).map(|view| ui::Elsewhere {
            spaces: elsewhere.clone(),
            machines: ui::Machines::new(view),
        }),
    };
    let rows = ui::space_tree_rows(
        listing,
        &statuses,
        &ui::repository_choices(repositories).await,
        Palette::stdout(ctx.json),
        output::stdout_width(ctx.json),
    );
    let listed: Vec<ListedSpace> = (workspaces.into_iter())
        .map(|workspace| ListedSpace::Here(workspace.into()))
        .chain(kept_chats.into_iter().map(ListedSpace::Here))
        .chain(elsewhere.into_iter().cloned().map(ListedSpace::Elsewhere))
        .collect();
    ctx.show(listed, |_| {
        for row in rows {
            outln!("{row}");
        }
    })?;
    Ok(0)
}

/// This machine's spaces that a list showing `hidden` shows: the
/// workspaces, then the spaces without a worktree, among which a shown task's
/// space lists as a chat does.
fn shown_here(spaces: Spaces, hidden: HiddenSpaces) -> (Vec<Workspace>, Vec<Space>) {
    let spaces = spaces.shown(hidden);
    let without_worktree = spaces.without_worktree();
    (spaces.into_workspaces(), without_worktree)
}

fn kept_chats(mut chats: Vec<Space>, filter: &listing::ListFilter) -> Vec<Space> {
    chats.retain(|chat| filter.keeps_chat(chat));
    chats
}

fn kept_elsewhere<'a>(
    view: Option<&'a HubView>,
    filter: &listing::ListFilter,
    chats: bool,
    hidden: HiddenSpaces,
) -> Vec<&'a Listed> {
    let spaces = view
        .into_iter()
        .flat_map(|view| view.directory.shown_spaces(hidden));
    spaces
        .filter(|remote| !chats || remote.space.kind() == SpaceKind::Chat)
        .filter(|remote| filter.keeps_remote(remote))
        .collect()
}

async fn kept_workspaces(
    ctx: &Context,
    mut workspaces: Vec<Workspace>,
    filter: &listing::ListFilter,
) -> Result<(Vec<Workspace>, ui::Statuses)> {
    let mut statuses = ui::Statuses {
        queued: queued_agents::entries(ctx).await?,
    };
    workspaces.retain(|workspace| filter.keeps_workspace(workspace, &statuses.shown(workspace)));
    (statuses.queued).retain(|entry| filter.keeps_listed_entry(entry, &workspaces));
    Ok((workspaces, statuses))
}

#[cfg(test)]
mod tests;
