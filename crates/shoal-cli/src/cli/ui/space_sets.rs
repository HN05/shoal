use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Query, Set, Way};

use super::{
    Acting,
    offers::{Offers, Shown},
    pick,
};
use crate::cli::{context::Context, leaf::Effect};

/// The spaces a set names, as the daemon resolves it for the caller, each
/// with its selector and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetSpaces {
    pub set: Set,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: SpaceId,
    /// Its selector and name, as a list shows it.
    pub line: String,
}

/// The spaces of `set`, every page of it, which takes an owner it leaves
/// out from the space the command acts in, warning of what it may lack.
pub(super) async fn resolve(ctx: &Context, set: Set) -> Result<SetSpaces> {
    let query = vec![Query::Set(set.clone())];
    let context = super::space_here(ctx).await?;
    let resolved = crate::client::spaces::resolve_set(&ctx.paths, query, context, Page::default());
    let resolved = resolved.await?;
    // Before anything is picked or confirmed, so the user knows what the
    // set may lack.
    for note in &resolved.partial {
        eprintln!("warning: {note}");
    }
    let members = (resolved.members.into_iter())
        .filter_map(|member| match member.entity {
            Entity::Space { id, name } => Some(Member {
                id,
                line: format!("{}  {name}", member.selector),
            }),
            _ => None,
        })
        .collect();
    Ok(SetSpaces { set, members })
}

fn names_none(set: &Set) -> String {
    match (set.from(), set.walk().as_slice()) {
        (Some(space), [only]) if only.way == Way::Itself => {
            format!("{set} matches no space, since {space} is in another state")
        }
        _ => format!("{set} matches no space you can access"),
    }
}

impl SetSpaces {
    /// It, refused when it names no space the caller reads, before any
    /// other target opens a picker.
    pub fn named(self) -> Result<Self> {
        ensure!(!self.members.is_empty(), "{}", names_none(&self.set));
        Ok(self)
    }

    /// The one space it selects where a command takes one: its only member,
    /// or none where several leave a picker to choose on a terminal. None,
    /// or several without a terminal, are refused, listing each.
    pub fn only(&self, interactive: bool) -> Result<Option<SpaceId>> {
        let Self { set, members } = self;
        match members.as_slice() {
            [] => bail!("{}", names_none(set)),
            [only] => Ok(Some(only.id.clone())),
            _ if interactive => Ok(None),
            _ => bail!(
                "{set} names several spaces, where one belongs; name one:\n  {}",
                lines(members).join("\n  ")
            ),
        }
    }
}

/// The members of a set a picker offers, as the daemons judge them by the
/// command's request: those it takes first, then those it refuses, with
/// the reason. Those without what it acts on are left out, and for a
/// command that acts `here`, those this machine's daemon did not judge.
pub(super) fn offered(
    members: Vec<Member>,
    offers: &Offers,
    here: bool,
) -> Vec<(Member, Option<String>)> {
    let mut offered: Vec<_> = (members.into_iter())
        .filter(|member| !here || offers.judged(&member.id))
        .filter_map(|member| match offers.shown(&member.id)? {
            Shown::Taken => Some((member, None)),
            Shown::Refused(reason) => Some((member, Some(reason.to_owned()))),
        })
        .collect();
    offered.sort_by_key(|(_, refusal)| refusal.is_some());
    offered
}

/// The space picked among `offered`, each shown with the reason the command
/// refuses it, if it does.
pub(super) fn pick_offered(ctx: &Context, offered: &[(Member, Option<String>)]) -> Result<SpaceId> {
    let entries = (offered.iter())
        .map(|(member, refusal)| {
            let line = match refusal {
                Some(reason) => format!("{}  (refused: {reason})", member.line),
                None => member.line.clone(),
            };
            (member.id.to_string(), line)
        })
        .collect();
    Ok(SpaceId::from(pick(ctx, "Space> ", entries)?))
}

fn lines(members: &[Member]) -> Vec<String> {
    members.iter().map(|member| member.line.clone()).collect()
}

/// What an action on every member of `sets` lists before it acts.
pub fn listing(sets: &[SetSpaces]) -> String {
    let mut text = String::new();
    for SetSpaces { set, members } in sets {
        let count = match members.len() {
            1 => "1 space".to_owned(),
            count => format!("{count} spaces"),
        };
        text.push_str(&format!("{set} names {count}:"));
        for line in lines(members) {
            text.push_str(&format!("\n  {line}"));
        }
        text.push('\n');
    }
    text
}

/// The members of `set` that `acting`, the command's request, takes, but
/// the space `own`, listed and confirmed before the action acts on them.
/// A member the request refuses is left out, as `own` is.
pub async fn confirmed_members_but(
    ctx: &Context,
    set: Set,
    acting: &Acting,
    own: Option<&SpaceId>,
) -> Result<Vec<SpaceSelector>> {
    let named = resolve(ctx, set).await?.named()?;
    let offers = Offers::of(ctx, acting).await;
    let set = taken_but(named, &offers, acting.acts_here(), own)?;
    confirm_sets(ctx, std::slice::from_ref(&set))?;
    Ok((set.members.into_iter())
        .map(|member| SpaceSelector::Id(member.id))
        .collect())
}

/// The members of `named` that `offers` takes, as a picker offers them, but
/// the space `own`. Unlike a set given beside other targets, a member the
/// command refuses is left out rather than refusing the set, unless it
/// leaves none.
fn taken_but(
    named: SetSpaces,
    offers: &Offers,
    here: bool,
    own: Option<&SpaceId>,
) -> Result<SetSpaces> {
    let SetSpaces { set, members } = named;
    let members: Vec<Member> = (offered(members, offers, here).into_iter())
        .filter(|(member, refusal)| refusal.is_none() && Some(&member.id) != own)
        .map(|(member, _)| member)
        .collect();
    ensure!(
        !members.is_empty(),
        "{set} names no space but your own or those this command refuses"
    );
    Ok(SetSpaces { set, members })
}

/// Before an action on every member of `sets`, list them and ask, as
/// [Confirmations](../../../../../docs/design/cli.md#confirmations) says.
/// The command's `--yes` answers, and the list is printed then too. A read
/// asks nothing.
pub fn confirm_sets(ctx: &Context, sets: &[SetSpaces]) -> Result<()> {
    if sets.is_empty() || ctx.effect == Effect::Read {
        return Ok(());
    }
    let listing = listing(sets);
    match ctx.answered {
        Some(true) => {
            if !ctx.json {
                eprint!("{listing}");
            }
            Ok(())
        }
        Some(false) => {
            let question = format!("{listing}Act on each?");
            ensure!(super::confirm(ctx, &question, "--yes")?, "canceled");
            Ok(())
        }
        None => {
            ensure!(
                ctx.interactive(),
                "{listing}confirming an action on a set needs a terminal; name each space instead"
            );
            let question = format!("{listing}Act on each?");
            ensure!(super::confirm(ctx, &question, "a terminal")?, "canceled");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
