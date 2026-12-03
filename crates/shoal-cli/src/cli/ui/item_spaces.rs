//! The space a space argument selects where it names an issue or PR: the
//! one space the daemon's lookup finds for the item, else one picked among
//! those it finds.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{FoundSpace, FoundSpaces},
    space_names::SpaceSelector,
};

use super::{Entries, found_lines, pick};
use crate::{
    cli::{
        args::{
            SpaceTargetArgs, SpaceTargets,
            space_arg::{ItemSpace, SpaceArg, SpaceItem},
        },
        context::Context,
        output::Palette,
    },
    model::SpaceTarget,
};

/// The space `given` selects, else the one `flags` name, with an issue or
/// PR resolved to the space whose own work it is.
pub async fn given_space(
    ctx: &Context,
    given: Option<SpaceArg>,
    flags: ItemSpace,
) -> Result<Option<SpaceSelector>> {
    match flags.or(given)? {
        Some(space) => Ok(Some(space_of(ctx, space).await?)),
        None => Ok(None),
    }
}

/// The spaces `given` select, then the one `flags` name, as
/// [`given_space`] resolves each.
pub async fn given_spaces(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
) -> Result<Vec<SpaceSelector>> {
    let mut spaces = Vec::new();
    for space in flags.and(given) {
        spaces.push(space_of(ctx, space).await?);
    }
    Ok(spaces)
}

/// The spaces `targets` select, with the one `--pr` or `--issue` names.
pub async fn space_targets(ctx: &Context, targets: SpaceTargetArgs) -> Result<SpaceTargets> {
    Ok(SpaceTargets {
        space: given_spaces(ctx, targets.space, targets.by_item).await?,
        all: targets.all,
        machines: targets.machines,
    })
}

/// The space `space` selects: its own selector, or the space of its issue
/// or PR.
pub async fn space_of(ctx: &Context, space: SpaceArg) -> Result<SpaceSelector> {
    match space {
        SpaceArg::Space(selector) => Ok(selector),
        SpaceArg::Item(item) => item_space(ctx, &item).await.map(SpaceSelector::Id),
    }
}

/// [`space_of`] for an optional argument.
pub async fn maybe_space_of(
    ctx: &Context,
    space: Option<SpaceArg>,
) -> Result<Option<SpaceSelector>> {
    given_space(ctx, space, ItemSpace::default()).await
}

async fn item_space(ctx: &Context, item: &SpaceItem) -> Result<SpaceId> {
    let target = SpaceTarget::Item {
        kind: item.kind.into(),
        input: item.input.clone(),
    };
    let found = crate::client::spaces::find_spaces(&ctx.paths, target).await?;
    warn_left_out(&found);
    match choice(item, found.spaces, ctx.interactive())? {
        Choice::One(id) => Ok(id),
        Choice::Pick(spaces) => {
            let entries = entries(&spaces, Palette::stderr(ctx.json));
            Ok(SpaceId::from(pick(ctx, "Space> ", entries)?))
        }
    }
}

/// Warn that the spaces of the other machines are left out of `found`, when
/// the hub could not be asked.
pub fn warn_left_out(found: &FoundSpaces) {
    if let Some(error) = &found.unreachable {
        eprintln!("warning: the other machines' spaces are left out: {error}");
    }
}

/// What selecting among the spaces an item finds comes to.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    One(SpaceId),
    /// Several, for a picker on a terminal.
    Pick(Vec<FoundSpace>),
}

/// The space among `spaces`, which the lookup found for `item`, that it
/// selects: the only one, or else a pick where the caller is `interactive`.
/// Without a terminal, several are refused, naming each.
fn choice(item: &SpaceItem, mut spaces: Vec<FoundSpace>, interactive: bool) -> Result<Choice> {
    match spaces.len() {
        0 => bail!("no space is assigned or opened {item}"),
        1 => Ok(Choice::One(spaces.remove(0).id)),
        _ if interactive => Ok(Choice::Pick(spaces)),
        _ => {
            let numbers: Vec<String> = (spaces.iter())
                .map(|space| space.number.to_string())
                .collect();
            bail!(
                "{item} selects several spaces: {}; pass one's number",
                numbers.join(", ")
            )
        }
    }
}

fn entries(spaces: &[FoundSpace], palette: Palette) -> Entries {
    (spaces.iter())
        .map(|space| space.id.to_string())
        .zip(found_lines(spaces, palette))
        .collect()
}

#[cfg(test)]
mod tests;
