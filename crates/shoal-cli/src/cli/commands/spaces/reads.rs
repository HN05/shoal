//! `shoal read` and `shoal unread`.
use anyhow::Result;

use crate::cli::{
    args::space::{ReadArgs, UnreadArgs},
    context::CommandContext,
    leaf::{LeafCommand, Prints},
    ui::{self, Acting, Fallback},
};
use crate::client::spaces;
use shoal_protocol::{
    model::{Access, Reads, WorktreeAccess},
    space_names::SpaceSelector,
};

impl LeafCommand for ReadArgs {
    const PATH: &'static [&'static str] = &["read"];
    type Output = Reads;
}

impl LeafCommand for UnreadArgs {
    const PATH: &'static [&'static str] = &["unread"];
    type Output = Reads;
}

/// Whether a command starts or ends reading.
#[derive(Debug, Clone, Copy)]
pub(in crate::cli::commands) enum Reading {
    Read,
    Unread,
}

/// Make the reader `args` names start or stop reading the worktrees of the
/// spaces it names, and show what it reads then.
pub(in crate::cli::commands) async fn read<C: Prints<Reads>>(
    ctx: &CommandContext<C>,
    reading: Reading,
    args: ReadArgs,
) -> Result<i32> {
    let acting = acting(reading, args.reads.clone());
    let reader = ui::select_space(ctx, args.space, Fallback::CurrentDirectory(&acting)).await?;
    let reads = match reading {
        Reading::Read => spaces::read(reader, args.reads),
        Reading::Unread => spaces::unread(reader, args.reads),
    };
    let reads = reads.send(&ctx.paths).await?;
    ctx.show(reads, |reads| outln!("{}", text(reads)))?;
    Ok(0)
}

/// What `reading` sends for the reader a picker offers.
pub(in crate::cli::commands) fn acting(reading: Reading, reads: Vec<SpaceSelector>) -> Acting {
    Acting::request(move |space| match reading {
        Reading::Read => spaces::read(space, reads.clone()),
        Reading::Unread => spaces::unread(space, reads.clone()),
    })
}

/// The worktrees the reader reads, one line each.
fn text(reads: &Reads) -> String {
    let reader = &reads.reader;
    let read: Vec<&WorktreeAccess> = (reader.accesses.iter())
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
