use anyhow::Result;
use shoal_protocol::entities::{Entity, Members};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Query, Set};

use crate::cli::{args::PageArgs, args::space::StatusArgs, context::CommandContext};

/// One line per member of the page `page` of `set`, which takes an owner
/// it leaves out from the space `context`, and where the next page starts.
pub(super) async fn show(
    ctx: &CommandContext<StatusArgs>,
    set: Set,
    context: Option<SpaceSelector>,
    page: &PageArgs,
) -> Result<()> {
    let query = vec![Query::Set(set)];
    let members = crate::client::spaces::resolve_set(&ctx.paths, query, context, page.page());
    let members = members.await?;
    if !ctx.json {
        for note in &members.partial {
            eprintln!("warning: {note}");
        }
    }
    ctx.show(members, |members| {
        for line in lines(members) {
            outln!("{line}");
        }
    })
}

/// Each member's selector and what names it, then how many the page shows
/// of all, with the cursor of the next.
fn lines(members: &Members) -> Vec<String> {
    let mut lines: Vec<String> = (members.members.iter())
        .map(|member| format!("{}  {}", member.selector, label(&member.entity)))
        .collect();
    if let Some(next) = members.next {
        lines.push(format!(
            "{} of {} shown; more with --after {next}",
            members.members.len(),
            members.total
        ));
    }
    lines
}

fn label(entity: &Entity) -> String {
    match entity {
        Entity::Space { name, .. } => name.to_string(),
        Entity::Machine { name, .. } | Entity::Repository { name, .. } => name.clone(),
        Entity::Item { url } => url.to_string(),
        Entity::Alert { .. } | Entity::Thread { .. } | Entity::Approval { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests;
