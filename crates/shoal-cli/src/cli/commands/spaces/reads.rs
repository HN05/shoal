use anyhow::Result;

use crate::cli::{
    args::space::{ReadArgs, UnreadArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand, Prints},
    ui::{self, Acting, Fallback},
};
use crate::client::spaces;
use shoal_protocol::{
    model::{Access, Reads, WorktreeAccess},
    space_names::SpaceSelector,
};

impl LeafCommand for ReadArgs {
    const PATH: &'static [&'static str] = &["read"];
    const EFFECT: Effect = Effect::Action;
    type Output = Reads;
}

impl LeafCommand for UnreadArgs {
    const PATH: &'static [&'static str] = &["unread"];
    const EFFECT: Effect = Effect::Action;
    type Output = Reads;
}

#[derive(Debug, Clone, Copy)]
pub(in crate::cli::commands) enum Reading {
    Read,
    Unread,
}

pub(in crate::cli::commands) async fn read<C: Prints<Reads>>(
    ctx: &CommandContext<C>,
    reading: Reading,
    args: ReadArgs,
) -> Result<i32> {
    let named = ui::named_currents(ctx, args.reads).await?;
    let acting = acting(reading, named.clone());
    let reader = ui::select_space(ctx, args.space, Fallback::Picker(&acting)).await?;
    let reads = match reading {
        Reading::Read => spaces::read(reader, named),
        Reading::Unread => spaces::unread(reader, named),
    };
    let reads = reads.send(&ctx.paths).await?;
    ctx.show(reads, |reads| outln!("{}", text(reads)))?;
    Ok(0)
}

pub(in crate::cli::commands) fn acting(reading: Reading, reads: Vec<SpaceSelector>) -> Acting {
    Acting::request(move |space| match reading {
        Reading::Read => spaces::read(space, reads.clone()),
        Reading::Unread => spaces::unread(space, reads.clone()),
    })
}

fn text(reads: &Reads) -> String {
    let reader = &reads.reader;
    let read: Vec<&WorktreeAccess> = (reader.accesses_elsewhere())
        .filter(|access| access.access == Access::Read)
        .collect();
    if read.is_empty() {
        return format!("Space {} reads no other space's worktree.", reader.label());
    }
    let lines: Vec<String> = (read.iter())
        .map(|read| format!("  {}", read.described()))
        .collect();
    format!("Space {} reads:\n{}", reader.label(), lines.join("\n"))
}

#[cfg(test)]
mod tests;
