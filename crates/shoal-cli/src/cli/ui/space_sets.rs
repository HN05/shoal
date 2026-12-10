use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Page};
use shoal_selectors::{Query, Set};

use super::pick;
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
/// out from the space the command acts in.
pub(super) async fn resolve(ctx: &Context, set: Set) -> Result<SetSpaces> {
    let query = vec![Query::Set(set.clone())];
    let context = super::space_here(ctx, super::Workspaces::Any).await?;
    let resolved = crate::client::spaces::resolve_set(&ctx.paths, query, context, Page::default());
    let members = (resolved.await?.members.into_iter())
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

impl SetSpaces {
    /// The one space it selects where a command takes one: its only member,
    /// or one picked on a terminal. None, or several without a terminal,
    /// are refused, listing each.
    pub fn one(self, ctx: &Context) -> Result<SpaceId> {
        let Self { set, mut members } = self;
        match members.len() {
            0 => bail!("{set} names no space you read"),
            1 => Ok(members.remove(0).id),
            _ if ctx.interactive() => {
                let entries = (members.iter())
                    .map(|member| (member.id.to_string(), member.line.clone()))
                    .collect();
                Ok(SpaceId::from(pick(ctx, "Space> ", entries)?))
            }
            _ => bail!(
                "{set} names several spaces, where one belongs; name one:\n  {}",
                lines(&members).join("\n  ")
            ),
        }
    }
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
