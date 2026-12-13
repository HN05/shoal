use anyhow::{Result, anyhow, bail, ensure};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::reach::Question;
use shoal_protocol::{
    model::{FoundSpace, FoundSpaces},
    space_names::SpaceSelector,
};
use shoal_selectors::Selector;

use super::{
    Entries,
    offers::{Offers, Shown},
    pick,
    rows::judged_found_lines,
    space_sets::{self, SetSpaces},
};
use crate::{
    cli::{
        args::{
            SpaceTargetArgs, SpaceTargets,
            space_arg::{ItemSpace, SpaceArg, SpaceItem},
        },
        context::Context,
        output::Palette,
        recent,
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
/// [`given_space`] resolves each. Every issue or PR is looked up, and `-`
/// and every number checked, before a picker opens for any of them, so a
/// target that selects nothing is refused first.
pub async fn given_spaces(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
) -> Result<Vec<SpaceSelector>> {
    let given = given_spaces_listed(ctx, given, flags).await?;
    space_sets::confirm_sets(ctx, &given.sets)?;
    Ok(given.spaces)
}

/// [`given_spaces`] for a command that lists what each set holds in its own
/// confirmation, as removal does with what it loses.
pub async fn given_spaces_listed(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
) -> Result<Given> {
    let looked_up = look_up_all(ctx, given, flags).await?;
    selected_all(ctx, judged(ctx, looked_up).await?).await
}

/// The spaces the arguments select, every member of a set among them, with
/// the sets themselves, which an action lists before it acts.
pub struct Given {
    pub spaces: Vec<SpaceSelector>,
    pub sets: Vec<SetSpaces>,
}

/// [`given_spaces`] for a command that acts only on this machine's spaces
/// and sends no request a daemon judges them by, such as cleanup: a picker
/// offers only this machine's spaces.
pub async fn given_spaces_here(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
) -> Result<Vec<SpaceSelector>> {
    given_spaces_among(ctx, given, flags, async || here(ctx).await).await
}

/// This machine's spaces the caller controls, by ID, which the commands
/// that act on them here may take.
async fn here(ctx: &Context) -> Result<Vec<SpaceId>> {
    let spaces = crate::client::spaces::list(&ctx.paths, Question::Control).await?;
    Ok(spaces.iter().map(|space| space.id.clone()).collect())
}

/// [`given_spaces`] for a command whose pickers offer only the spaces
/// `among` lists, such as resume's resumable ones, and which sends no
/// request a daemon judges them by. It lists them only once a picker will
/// open.
pub async fn given_spaces_among(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
    among: impl AsyncFnOnce() -> Result<Vec<SpaceId>>,
) -> Result<Vec<SpaceSelector>> {
    let looked_up = look_up_among(ctx, given, flags, among).await?;
    let given = selected_all(ctx, judged(ctx, looked_up).await?).await?;
    space_sets::confirm_sets(ctx, &given.sets)?;
    Ok(given.spaces)
}

async fn look_up_among(
    ctx: &Context,
    given: Vec<SpaceArg>,
    flags: ItemSpace,
    among: impl AsyncFnOnce() -> Result<Vec<SpaceId>>,
) -> Result<Vec<Target>> {
    let mut looked_up = look_up_all(ctx, given, flags).await?;
    if looked_up.iter().any(Target::chooses) {
        keep_among(&mut looked_up, &among().await?)?;
    }
    Ok(looked_up)
}

/// Every target looked up, and `-` and every number checked when a picker
/// will open or a set is among them, before a picker or a set's
/// confirmation asks anything.
async fn look_up_all(ctx: &Context, given: Vec<SpaceArg>, flags: ItemSpace) -> Result<Vec<Target>> {
    let mut looked_up = Vec::new();
    for space in flags.and(given) {
        looked_up.push(look_up(ctx, space).await?.0);
    }
    if looked_up.iter().any(Target::chooses) {
        resolve_previous(ctx, &mut looked_up).await?;
        check_numbers(ctx, &mut looked_up).await?;
    }
    Ok(looked_up)
}

/// Every one of `spaces` looked up, as [`look_up`] does, and when a picker
/// will open, `-` and every number checked first, as [`given_spaces`] does,
/// for a command that picks each when it needs it.
pub async fn look_up_each(ctx: &Context, spaces: Vec<SpaceArg>) -> Result<Vec<LookedUp>> {
    let looked_up = look_up_all(ctx, spaces, ItemSpace::default()).await?;
    let judged = judged(ctx, looked_up).await?;
    Ok(judged.into_iter().map(LookedUp).collect())
}

/// [`look_up_each`] for a command that acts only on this machine's spaces
/// and sends no request a daemon judges them by, such as absorb: its
/// pickers offer only this machine's spaces.
pub async fn look_up_each_here(ctx: &Context, spaces: Vec<SpaceArg>) -> Result<Vec<LookedUp>> {
    let looked_up =
        look_up_among(ctx, spaces, ItemSpace::default(), async || here(ctx).await).await?;
    let judged = judged(ctx, looked_up).await?;
    Ok(judged.into_iter().map(LookedUp).collect())
}

/// `targets`, with what each picker would offer judged by the command's
/// request once for them all, so a target the command takes none of is
/// refused before any picker opens.
async fn judged(ctx: &Context, targets: Vec<Target>) -> Result<Vec<Target>> {
    if !targets.iter().any(Target::chooses) {
        return Ok(targets);
    }
    let (offers, here) = offers_for(ctx).await;
    judge(targets, &offers, here)
}

/// Turns each target's picker into what `offers` offers of it, refusing a
/// target left with none, and the only space a target selects where the
/// command refuses it.
fn judge(targets: Vec<Target>, offers: &Offers, here: bool) -> Result<Vec<Target>> {
    (targets.into_iter())
        .map(|target| match target {
            Target::Item(item, Choice::Pick(found)) => {
                let offered = offered(found, offers, here);
                ensure!(
                    !offered.is_empty(),
                    "{item} matches no eligible space for this command"
                );
                Ok(Target::Item(item, Choice::Offered(offered)))
            }
            Target::Item(item, Choice::One(id)) => {
                taken(&id, offers, here)
                    .map_err(|why| anyhow!("the space linked to {item} is {why}"))?;
                Ok(Target::Item(item, Choice::One(id)))
            }
            Target::Numbered(number, id) => {
                taken(&id, offers, here).map_err(|why| {
                    anyhow!("space {number} is {why}", number = Selector::from(number))
                })?;
                Ok(Target::Numbered(number, id))
            }
            Target::Set(set) => Ok(Target::Set(judged_set(set, offers, here)?)),
            // An ID no daemon judged, such as a removed space's or a queued
            // launch's, is left to the command, as `taken` offers it.
            Target::Named(SpaceSelector::Id(id)) => {
                taken(&id, offers, here).map_err(|why| anyhow!("space {id} is {why}"))?;
                Ok(Target::Named(SpaceSelector::Id(id)))
            }
            target => Ok(target),
        })
        .collect()
}

/// `set` without the members the command lacks what to act on in, refused
/// when it refuses any member or takes none.
fn judged_set(set: SetSpaces, offers: &Offers, here: bool) -> Result<SetSpaces> {
    let SetSpaces { set, members } = set;
    let offered = space_sets::offered(members, offers, here);
    let refused: Vec<String> = (offered.iter())
        .filter_map(|(member, refusal)| Some(format!("{}: {}", member.line, refusal.as_ref()?)))
        .collect();
    ensure!(
        refused.is_empty(),
        "{set} includes spaces unavailable for this command:\n  {}",
        refused.join("\n  ")
    );
    ensure!(
        !offered.is_empty(),
        "{set} matches no eligible space for this command"
    );
    let members = offered.into_iter().map(|(member, _)| member).collect();
    Ok(SetSpaces { set, members })
}

async fn selected_all(ctx: &Context, looked_up: Vec<Target>) -> Result<Given> {
    let mut given = Given {
        spaces: Vec::new(),
        sets: Vec::new(),
    };
    for target in looked_up {
        match target {
            Target::Set(set) => {
                let members = set.members.iter().map(|member| &member.id);
                given.spaces.extend(members.map(SpaceSelector::id));
                given.sets.push(set);
            }
            target => given.spaces.push(LookedUp(target).selected(ctx).await?),
        }
    }
    Ok(given)
}

/// Leaves only the spaces in `among` of those each target's picker offers,
/// refusing a target left with none, or whose only space is not among
/// them, before any picker opens.
fn keep_among(targets: &mut [Target], among: &[SpaceId]) -> Result<()> {
    for target in targets.iter_mut() {
        match target {
            Target::Item(_, Choice::Pick(found)) => found.retain(|space| among.contains(&space.id)),
            Target::Set(set) => set.members.retain(|member| among.contains(&member.id)),
            _ => {}
        }
    }
    for target in targets.iter() {
        let taken = match target {
            Target::Item(_, Choice::Pick(found)) => !found.is_empty(),
            Target::Item(_, Choice::One(id)) | Target::Numbered(_, id) => among.contains(id),
            Target::Set(set) => !set.members.is_empty(),
            Target::Item(_, Choice::Offered(_)) | Target::Named(_) => true,
        };
        match target {
            Target::Item(item, _) => {
                ensure!(taken, "{item} matches no eligible space for this command")
            }
            Target::Numbered(number, _) => {
                ensure!(
                    taken,
                    "space {number} is unavailable for this command",
                    number = Selector::from(number)
                )
            }
            Target::Set(set) => {
                ensure!(
                    taken,
                    "{} matches no eligible space for this command",
                    set.set
                )
            }
            Target::Named(_) => {}
        }
    }
    Ok(())
}

/// A space argument whose issue or PR the daemon has looked up. It picks
/// among the spaces found only once [`LookedUp::selected`] asks for its
/// space, so a command looks up every argument before a picker opens.
pub struct LookedUp(Target);

/// `space`, with its issue or PR looked up and refused when it selects no
/// space, or several without a terminal.
async fn look_up(ctx: &Context, space: SpaceArg) -> Result<LookedUp> {
    Ok(LookedUp(match space {
        SpaceArg::Space(SpaceSelector::Current(current)) => {
            Target::Named(SpaceSelector::Id(super::current_space(ctx, current).await?))
        }
        SpaceArg::Space(selector) => Target::Named(selector),
        SpaceArg::Set(set) => Target::Set(space_sets::resolve(ctx, set).await?.named()?),
        SpaceArg::Item(item) => {
            let choice = choice_for(ctx, &item).await?;
            Target::Item(item, choice)
        }
    }))
}

impl LookedUp {
    pub async fn maybe_selected(
        looked_up: Option<Self>,
        ctx: &Context,
    ) -> Result<Option<SpaceSelector>> {
        match looked_up {
            Some(looked_up) => Ok(Some(looked_up.selected(ctx).await?)),
            None => Ok(None),
        }
    }

    /// The space it selects, picked among several on a terminal.
    pub async fn selected(self, ctx: &Context) -> Result<SpaceSelector> {
        Ok(match self.0 {
            Target::Named(selector) => selector,
            // The space checked, though its number may pass to another
            // while a picker waits.
            Target::Numbered(_, id) => SpaceSelector::Id(id),
            Target::Item(_, Choice::One(id)) => SpaceSelector::Id(id),
            Target::Item(item, Choice::Pick(found)) => {
                SpaceSelector::Id(pick_among(ctx, &item, found).await?)
            }
            Target::Item(_, Choice::Offered(offered)) => {
                SpaceSelector::Id(pick_offered(ctx, &offered)?)
            }
            Target::Set(set) => SpaceSelector::Id(set_space(ctx, set).await?),
        })
    }
}

fn numbers(targets: &[Target]) -> Vec<SpaceSelector> {
    (targets.iter())
        .filter_map(|target| match target {
            Target::Named(selector @ SpaceSelector::Number(_)) => Some(selector.clone()),
            _ => None,
        })
        .collect()
}

#[derive(Debug)]
enum Target {
    Named(SpaceSelector),
    /// A space named by number, which the daemon found as `SpaceId`.
    Numbered(SpaceNumber, SpaceId),
    Item(SpaceItem, Choice),
    /// A set, with the spaces the daemon resolved it to.
    Set(SetSpaces),
}

impl Target {
    fn picks(&self) -> bool {
        matches!(self, Self::Item(_, Choice::Pick(_) | Choice::Offered(_)))
    }

    /// Whether it selects among spaces, which a command that takes only
    /// some narrows first: a picker's or a set's.
    fn chooses(&self) -> bool {
        self.picks() || matches!(self, Self::Set(_))
    }
}

/// Resolves `-` among `targets` to the space it selects, refusing it where
/// the command keeps no history or the history is empty.
async fn resolve_previous(ctx: &Context, targets: &mut [Target]) -> Result<()> {
    for target in targets {
        if let Target::Named(selector) = target
            && recent::is_previous(selector)
        {
            *selector = SpaceSelector::Id(recent::previous(ctx).await?);
        }
    }
    Ok(())
}

/// Refuses a number among `targets` that selects no space, and keeps the
/// ID of the space each other names, which a picker's command judges. An
/// ID is left to the command, since it may name a removed space, which
/// restore takes, or a queued launch, which rm and stop take.
async fn check_numbers(ctx: &Context, targets: &mut [Target]) -> Result<()> {
    let numbers = numbers(targets);
    if numbers.is_empty() {
        return Ok(());
    }
    let found = crate::client::spaces::select(&ctx.paths, numbers, Vec::new(), false).await?;
    for target in targets {
        if let Target::Named(SpaceSelector::Number(number)) = target
            && let Some(space) = found.iter().find(|space| space.number() == *number)
        {
            *target = Target::Numbered(*number, space.id().clone());
        }
    }
    Ok(())
}

fn taken(id: &SpaceId, offers: &Offers, here: bool) -> std::result::Result<(), String> {
    let shown = (!here || offers.judged(id))
        .then(|| offers.shown(id))
        .flatten();
    match shown {
        Some(Shown::Taken) => Ok(()),
        Some(Shown::Refused(reason)) => Err(format!("unavailable for this command: {reason}")),
        None => Err("unavailable for this command".to_owned()),
    }
}

pub async fn space_targets_among(
    ctx: &Context,
    targets: SpaceTargetArgs,
    among: impl AsyncFnOnce() -> Result<Vec<SpaceId>>,
) -> Result<SpaceTargets> {
    Ok(SpaceTargets {
        space: given_spaces_among(ctx, targets.space, targets.by_item, among).await?,
        all: targets.all,
        machines: targets.machines,
    })
}

pub async fn space_targets(ctx: &Context, targets: SpaceTargetArgs) -> Result<SpaceTargets> {
    Ok(SpaceTargets {
        space: given_spaces(ctx, targets.space, targets.by_item).await?,
        all: targets.all,
        machines: targets.machines,
    })
}

pub async fn space_of(ctx: &Context, space: SpaceArg) -> Result<SpaceSelector> {
    match space {
        // `-` stays for the command, which may return to another machine's.
        SpaceArg::Space(selector) => super::named_current(ctx, selector).await,
        SpaceArg::Set(set) => Ok(SpaceSelector::Id(
            set_space(ctx, space_sets::resolve(ctx, set).await?).await?,
        )),
        SpaceArg::Item(item) => item_space(ctx, &item).await.map(SpaceSelector::Id),
    }
}

pub async fn maybe_space_of(
    ctx: &Context,
    space: Option<SpaceArg>,
) -> Result<Option<SpaceSelector>> {
    given_space(ctx, space, ItemSpace::default()).await
}

async fn item_space(ctx: &Context, item: &SpaceItem) -> Result<SpaceId> {
    match choice_for(ctx, item).await? {
        Choice::One(id) => Ok(id),
        Choice::Pick(spaces) => pick_among(ctx, item, spaces).await,
        Choice::Offered(offered) => pick_offered(ctx, &offered),
    }
}

async fn choice_for(ctx: &Context, item: &SpaceItem) -> Result<Choice> {
    let target = SpaceTarget::Item {
        kind: item.kind.into(),
        input: item.input.clone().resolve(ctx).await?,
    };
    let found = crate::client::spaces::find_spaces(&ctx.paths, target).await?;
    warn_left_out(&found);
    let spaces = match (found.spaces.len() > 1, &ctx.acting) {
        (true, Some(acting)) => {
            let offers = Offers::of(ctx, acting).await;
            taken_among(item, found.spaces, &offers, acting.acts_here())?
        }
        _ => found.spaces,
    };
    choice(item, spaces, ctx.interactive())
}

/// The spaces among `spaces`, which the lookup found for `item`, that a
/// picker would offer for the command's request, as `offers` judges them,
/// so an item is ambiguous only among the spaces the command may act on.
/// Refused where it offers none.
fn taken_among(
    item: &SpaceItem,
    spaces: Vec<FoundSpace>,
    offers: &Offers,
    here: bool,
) -> Result<Vec<FoundSpace>> {
    let offered = offered(spaces, offers, here);
    ensure!(
        !offered.is_empty(),
        "{item} matches no eligible space for this command"
    );
    Ok(offered.into_iter().map(|(space, _)| space).collect())
}

/// The space `set` selects where a command takes one: its only member, or
/// one picked among those the command's request takes, as the daemons
/// judge them.
async fn set_space(ctx: &Context, set: SetSpaces) -> Result<SpaceId> {
    if let Some(only) = set.only(ctx.interactive())? {
        return Ok(only);
    }
    let (offers, here) = offers_for(ctx).await;
    let offered = space_sets::offered(set.members, &offers, here);
    ensure!(
        !offered.is_empty(),
        "{} matches no eligible space for this command",
        set.set
    );
    space_sets::pick_offered(ctx, &offered)
}

async fn pick_among(ctx: &Context, item: &SpaceItem, spaces: Vec<FoundSpace>) -> Result<SpaceId> {
    let (offers, here) = offers_for(ctx).await;
    let offered = offered(spaces, &offers, here);
    ensure!(
        !offered.is_empty(),
        "{item} matches no eligible space for this command"
    );
    pick_offered(ctx, &offered)
}

fn pick_offered(ctx: &Context, offered: &[(FoundSpace, Option<String>)]) -> Result<SpaceId> {
    let entries = entries(offered, Palette::stderr(ctx.json));
    Ok(SpaceId::from(pick(ctx, "Space> ", entries)?))
}

/// What the daemons say of the request the command declares, and whether it
/// acts on this machine's spaces in its own process; nothing for a command
/// that declares none.
async fn offers_for(ctx: &Context) -> (Offers, bool) {
    match &ctx.acting {
        Some(acting) => (Offers::of(ctx, acting).await, acting.acts_here()),
        None => (Offers::default(), false),
    }
}

pub fn warn_left_out(found: &FoundSpaces) {
    if let Some(error) = &found.unreachable {
        eprintln!("warning: the other machines' spaces are left out: {error}");
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Choice {
    One(SpaceId),
    /// Several, for a picker on a terminal.
    Pick(Vec<FoundSpace>),
    /// Several, as the command's request judges them: those a picker
    /// offers, each with the reason the command refuses it, if it does.
    Offered(Vec<(FoundSpace, Option<String>)>),
}

/// The space among `spaces`, which the lookup found for `item`, that it
/// selects: the only one, or else a pick where the caller is `interactive`.
/// Without a terminal, several are refused, naming each.
fn choice(item: &SpaceItem, mut spaces: Vec<FoundSpace>, interactive: bool) -> Result<Choice> {
    match spaces.len() {
        0 => bail!("no space opened {item} or has it assigned"),
        1 => Ok(Choice::One(spaces.remove(0).id)),
        _ if interactive => Ok(Choice::Pick(spaces)),
        _ => {
            let numbers: Vec<String> = (spaces.iter())
                .map(|space| Selector::from(space.number).to_string())
                .collect();
            bail!(
                "{item} matches several spaces ({}). Specify one of these space selectors",
                numbers.join(", ")
            )
        }
    }
}

/// The spaces among `spaces` a picker offers, as the daemons judge them by
/// the command's request: those it takes first, then those it refuses, with
/// the reason. Those without what it acts on are left out, and for a
/// command that acts `here`, in its own process, those of other machines,
/// which this machine's daemon does not judge.
fn offered(
    spaces: Vec<FoundSpace>,
    offers: &Offers,
    here: bool,
) -> Vec<(FoundSpace, Option<String>)> {
    let mut offered: Vec<_> = (spaces.into_iter())
        .filter(|space| !here || offers.judged(&space.id))
        .filter_map(|space| match offers.shown(&space.id)? {
            Shown::Taken => Some((space, None)),
            Shown::Refused(reason) => Some((space, Some(reason.to_owned()))),
        })
        .collect();
    offered.sort_by_key(|(_, refusal)| refusal.is_some());
    offered
}

fn entries(spaces: &[(FoundSpace, Option<String>)], palette: Palette) -> Entries {
    (spaces.iter())
        .map(|(space, _)| space.id.to_string())
        .zip(judged_found_lines(spaces, palette))
        .collect()
}

#[cfg(test)]
mod tests;
