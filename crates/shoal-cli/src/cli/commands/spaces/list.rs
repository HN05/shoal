use crate::cli::{
    args::space::ListArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;
use shoal_protocol::hub::{
    MachineSelector,
    directory::{HubView, Listed},
};
use shoal_protocol::reach::Question;

use crate::cli::{
    commands::{listing, queued_agents},
    everywhere,
    output::{self, Palette},
    ui,
};
use crate::client::output::spaces::{ListedOn, ListedSpace};
use crate::model::{HiddenSpaces, QueueEntry, Space, Spaces, Workspace};
use shoal_ids::space_ids::SpaceId;
use std::collections::HashSet;

impl LeafCommand for ListArgs {
    const PATH: &'static [&'static str] = &["list"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<ListedSpace>;
}

pub(in crate::cli::commands) async fn list(
    ctx: &CommandContext<ListArgs>,
    filter: &listing::ListFilter,
    machine: Option<&MachineSelector>,
    chats: bool,
    hidden: HiddenSpaces,
) -> Result<i32> {
    // Hidden spaces too, whose numbers the rows of the tasks queued in them
    // lead with; the list leaves them out below.
    let everywhere = everywhere::spaces(ctx, HiddenSpaces::Shown, Question::Read).await?;
    let machine = match everywhere.elsewhere.as_ref() {
        Some(view) => listing::MachineFilter::resolve(machine, view)?,
        None => {
            let selected = super::super::listing_machine::select(ctx, machine.cloned()).await?;
            listing::MachineFilter::selected(selected.as_ref())
        }
    };
    let numbers = queued_agents::numbers_anywhere(&everywhere);
    let controlled = everywhere.controlled;
    let (here, view) = (shown_here(everywhere.here, hidden), everywhere.elsewhere);
    let queues = queued_agents::here(ctx).await?;
    let queued = (queues.entries.into_iter())
        .map(|listed| listed.entry)
        .collect();
    let (here, queued) = on_this_machine(here, queued, &machine);
    let (workspaces, kept_chats, mut statuses) = kept_here(here, queued, filter, chats);
    statuses.numbers = numbers;
    statuses.running = queues.running;
    let elsewhere = kept_elsewhere(view.as_ref(), (filter, &machine), chats, hidden);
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
    let controls = |id: &SpaceId| controlled.contains(id);
    let listed: Vec<ListedSpace> = (workspaces.into_iter())
        .map(|workspace| ListedOn::Here(workspace.into()))
        .chain(kept_chats.into_iter().map(ListedOn::Here))
        .chain(elsewhere.into_iter().cloned().map(ListedOn::Elsewhere))
        .map(|space| ListedSpace {
            controls: controls(space.id()),
            space,
        })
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

/// This machine's spaces and `queued` entries, none where `machine` names
/// another.
fn on_this_machine(
    here: (Vec<Workspace>, Vec<Space>),
    queued: Vec<QueueEntry>,
    machine: &listing::MachineFilter,
) -> ((Vec<Workspace>, Vec<Space>), Vec<QueueEntry>) {
    match machine.keeps_here() {
        true => (here, queued),
        false => Default::default(),
    }
}

/// The spaces of `here` and the `queued` entries the filters keep, each
/// space by every status its row shows, an entry queued in it among them.
/// Under `--chats`, only the spaces without a worktree and the entries in
/// them.
fn kept_here(
    (workspaces, without_worktree): (Vec<Workspace>, Vec<Space>),
    queued: Vec<QueueEntry>,
    filter: &listing::ListFilter,
    chats: bool,
) -> (Vec<Workspace>, Vec<Space>, ui::Statuses) {
    let mut statuses = ui::Statuses {
        queued,
        ..ui::Statuses::default()
    };
    let mut workspaces = match chats {
        true => Vec::new(),
        false => workspaces,
    };
    workspaces.retain(|workspace| filter.keeps_workspace(workspace, &statuses.shown(workspace)));
    let mut kept = without_worktree;
    kept.retain(|space| filter.keeps_chat(space, &statuses.shown(space)));
    let listed: HashSet<SpaceId> = (workspaces.iter().map(|workspace| workspace.id.clone()))
        .chain(kept.iter().map(|space| space.id.clone()))
        .collect();
    (statuses.queued).retain(|entry| match chats {
        true => entry.space().is_some_and(|id| listed.contains(id)),
        false => filter.keeps_listed_entry(entry, &listed),
    });
    (workspaces, kept, statuses)
}

fn kept_elsewhere<'a>(
    view: Option<&'a HubView>,
    (filter, machine): (&listing::ListFilter, &listing::MachineFilter),
    chats: bool,
    hidden: HiddenSpaces,
) -> Vec<&'a Listed> {
    let spaces = view
        .into_iter()
        .flat_map(|view| view.directory.shown_spaces(hidden));
    spaces
        .filter(|remote| !chats || remote.space.worktree.is_none())
        .filter(|remote| machine.keeps_remote(remote) && filter.keeps_remote(remote))
        .collect()
}

#[cfg(test)]
mod tests;
