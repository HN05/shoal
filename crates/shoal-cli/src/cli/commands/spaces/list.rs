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
use crate::model::{HiddenSpaces, QueueEntry, Space};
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
    no_worktree: bool,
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
    let (here, view) = (everywhere.here.shown(hidden).0, everywhere.elsewhere);
    let queues = queued_agents::here(ctx).await?;
    let queued = (queues.entries.into_iter())
        .map(|listed| listed.entry)
        .collect();
    let (here, queued) = on_this_machine(here, queued, &machine);
    let (spaces, mut statuses) = kept_here(here, queued, filter, no_worktree);
    statuses.numbers = numbers;
    statuses.running = queues.running;
    let elsewhere = kept_elsewhere(view.as_ref(), (filter, &machine), no_worktree, hidden);
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let listing = ui::Listing {
        spaces: &spaces,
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
    let listed: Vec<ListedSpace> = (spaces.into_iter())
        .map(ListedOn::Here)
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

/// This machine's spaces and `queued` entries, none where `machine` names
/// another.
fn on_this_machine(
    here: Vec<Space>,
    queued: Vec<QueueEntry>,
    machine: &listing::MachineFilter,
) -> (Vec<Space>, Vec<QueueEntry>) {
    match machine.keeps_here() {
        true => (here, queued),
        false => Default::default(),
    }
}

/// The spaces of `here` and the `queued` entries the filters keep, each
/// space by every status its row shows, an entry queued in it among them.
/// Under `--no-worktree`, only the spaces without one and the entries in
/// them.
fn kept_here(
    mut spaces: Vec<Space>,
    queued: Vec<QueueEntry>,
    filter: &listing::ListFilter,
    no_worktree: bool,
) -> (Vec<Space>, ui::Statuses) {
    let mut statuses = ui::Statuses {
        queued,
        ..ui::Statuses::default()
    };
    spaces.retain(|space| {
        (!no_worktree || space.worktree().is_none())
            && filter.keeps_space(space, &statuses.shown(space))
    });
    let listed: HashSet<SpaceId> = spaces.iter().map(|space| space.id.clone()).collect();
    (statuses.queued).retain(|entry| match no_worktree {
        true => entry.space().is_some_and(|id| listed.contains(id)),
        false => filter.keeps_listed_entry(entry, &listed),
    });
    (spaces, statuses)
}

fn kept_elsewhere<'a>(
    view: Option<&'a HubView>,
    (filter, machine): (&listing::ListFilter, &listing::MachineFilter),
    no_worktree: bool,
    hidden: HiddenSpaces,
) -> Vec<&'a Listed> {
    let spaces = view
        .into_iter()
        .flat_map(|view| view.directory.shown_spaces(hidden));
    spaces
        .filter(|remote| !no_worktree || remote.space.worktree.is_none())
        .filter(|remote| machine.keeps_remote(remote) && filter.keeps_remote(remote))
        .collect()
}

#[cfg(test)]
mod tests;
