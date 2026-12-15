use crate::cli::{args::sessions::RestoreArgs, context::CommandContext};
use anyhow::{Result, bail};
use shoal_protocol::reach::Question;
use shoal_selectors::Selector;

use crate::client::output::restore::Restorable;
use crate::{
    cli::{context::Context, ui},
    model::RemovedSpace,
};
use shoal_protocol::space_names::SpaceSelector;

/// Each once, and a workspace before a chat in its worktree. `None` once it
/// listed them, without a terminal or anything to pick.
pub(super) async fn removed(
    ctx: &CommandContext<RestoreArgs>,
    names: Vec<SpaceSelector>,
) -> Result<Option<Vec<RemovedSpace>>> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    if let Some(space) = names.iter().find_map(|name| spaces.find(name)) {
        let number = space.number;
        bail!(
            "space {number} is not removed; resume its agent with `shoal resume {number}`",
            number = Selector::from(number)
        );
    }
    let removed = crate::client::removal::removed(&ctx.paths).await?;
    let mut selected = match names.is_empty() {
        true => match pick(ctx, &removed)? {
            Some(picked) => picked,
            None => {
                let restorable = Restorable { removed };
                ctx.show(restorable, print_restorable)?;
                return Ok(None);
            }
        },
        false => named(ctx, removed, names).await?,
    };
    selected.sort_by_key(|space| !space.had_worktree());
    Ok(Some(selected))
}

/// The removed spaces `names` names among `removed`, each once, asking the
/// daemon for one the list leaves out, which it refuses with why.
async fn named(
    ctx: &Context,
    removed: Vec<RemovedSpace>,
    names: Vec<SpaceSelector>,
) -> Result<Vec<RemovedSpace>> {
    let mut selected: Vec<RemovedSpace> = Vec::new();
    for name in names {
        let found = (removed.iter()).find(|space| name.given_id() == Some(&space.space_id));
        let space = match found {
            Some(space) => space.clone(),
            None => crate::client::removal::removed_space(&ctx.paths, name, None).await?,
        };
        if !selected
            .iter()
            .any(|named| named.space_id == space.space_id)
        {
            selected.push(space);
        }
    }
    Ok(selected)
}

pub(super) async fn check_placements(
    ctx: &Context,
    removed: &[RemovedSpace],
    parent: &SpaceSelector,
) -> Result<()> {
    for space in removed {
        let selector = SpaceSelector::id(&space.space_id);
        crate::client::removal::removed_space(&ctx.paths, selector, Some(parent.clone())).await?;
    }
    Ok(())
}

fn pick(ctx: &Context, removed: &[RemovedSpace]) -> Result<Option<Vec<RemovedSpace>>> {
    if removed.is_empty() || !ctx.interactive() {
        return Ok(None);
    }
    let entries = removed
        .iter()
        .map(|space| space.space_id.to_string())
        .zip(super::reopen::removed_lines(removed))
        .collect();
    let picked = ui::pick_many(ctx, "Spaces> ", entries)?;
    Ok(Some(
        (removed.iter())
            .filter(|space| picked.contains(&space.space_id.to_string()))
            .cloned()
            .collect(),
    ))
}

fn print_restorable(restorable: &Restorable) {
    let removed = &restorable.removed;
    if removed.is_empty() {
        outln!("No removed spaces to restore");
    }
    let lines = super::reopen::removed_lines(removed);
    let (workspaces, chats) = by_worktree(removed.iter().zip(lines));
    for (heading, group) in [
        ("Removed workspaces:", workspaces),
        ("Removed chats:", chats),
    ] {
        if !group.is_empty() {
            outln!("{heading}");
        }
        for (_, line) in group {
            outln!("  {line}");
        }
    }
}

/// Listed removed spaces, each with what shows for it.
type Listed<'a, T> = Vec<(&'a RemovedSpace, T)>;

/// The `listed` spaces whose agents worked in a worktree, and the others.
pub(super) fn by_worktree<'a, T>(
    listed: impl Iterator<Item = (&'a RemovedSpace, T)>,
) -> (Listed<'a, T>, Listed<'a, T>) {
    listed.partition(|(space, _)| space.had_worktree())
}
