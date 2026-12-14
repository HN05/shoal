use crate::cli::args::coordination::PriorityArgs;
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;
use futures_util::future::join_all;

use crate::{
    cli::ui::{self, Acting, Fallback},
    client::{
        output::priority::{PrioritizedSpaces, Priority as Output},
        spaces,
    },
};
use shoal_protocol::{
    model::{Located, Updated},
    priority::{Prioritized, Priority},
    protocol::SpaceChange,
    space_names::SpaceSelector,
};

impl LeafCommand for PriorityArgs {
    const PATH: &'static [&'static str] = &["priority"];
    const EFFECT: Effect = Effect::Action;
    type Output = Output;
}

pub(super) async fn run(
    ctx: &CommandContext<PriorityArgs>,
    space: Option<SpaceSelector>,
    value: Priority,
    recursive: bool,
) -> Result<i32> {
    let setting = setting(value);
    let space = ui::select_space(ctx, space, Fallback::Picker(&setting)).await?;
    if recursive {
        return set_below(ctx, space, value).await;
    }
    let set = set_priority(ctx, space, value).await?;
    ctx.show(set, |set| outln!("{}", set_message(set)))?;
    Ok(0)
}

pub(super) fn setting(value: Priority) -> Acting {
    Acting::request(move |space| spaces::set_space(space, SpaceChange::priority(value)))
}

/// The daemon selects the space and those below it that the caller's scope
/// reaches, on every machine; each request goes to its space's machine,
/// which checks it there. One failure does not keep the others unset.
async fn set_below(
    ctx: &CommandContext<PriorityArgs>,
    space: SpaceSelector,
    value: Priority,
) -> Result<i32> {
    let located = crate::client::spaces::select(&ctx.paths, vec![space], Vec::new(), true).await?;
    let sets = located
        .iter()
        .map(|space| set_priority(ctx, SpaceSelector::id(space.id()), value));
    let results = join_all(sets).await;
    let mut report = ui::Report::new("set the priority of");
    for (space, result) in located.iter().zip(results) {
        match result {
            Ok(set) => report.done(ctx, &set_message(&set), set),
            Err(error) => report.failed(ctx, &name(space), &error),
        }
    }
    report.finish(ctx, "", |set, failed| PrioritizedSpaces { set, failed })
}

async fn set_priority(
    ctx: &CommandContext<PriorityArgs>,
    space: SpaceSelector,
    priority: Priority,
) -> Result<Prioritized> {
    let updated = spaces::set_space(space, SpaceChange::priority(priority))
        .send(&ctx.paths)
        .await?;
    let space = match updated {
        Updated::Space(updated) => updated.space.name,
        Updated::Pooled(pooled) => pooled.space.space.name,
    };
    Ok(Prioritized { space, priority })
}

fn set_message(set: &Prioritized) -> String {
    format!("{}: priority {}.", set.space, set.priority)
}

fn name(space: &Located) -> String {
    match space {
        Located::Here(space) => space.name.to_string(),
        Located::Elsewhere { space, machine } => {
            super::space_selection::on_machine(&space.space.name, Some(&machine.name))
        }
    }
}
