//! `shoal queue start --attach`.
use anyhow::{Result, bail};

use crate::{
    cli::{commands::sessions, context::CommandContext, leaf::Prints},
    model::{MachineEntry, QueueEntry},
};

use super::selection::Selected;
use shoal_protocol::space_names::SpaceSelector;

/// Whether starting `listed` starts an agent's session to attach to: a
/// launch's or a restore's of this machine's queue.
pub(super) fn offered(listed: &MachineEntry) -> bool {
    listed.here && listed.entry.kind.starts_session()
}

/// Refuse to attach to the entry `selected` when starting it starts no
/// agent's session here, such as a CI job, a command or another machine's
/// entry, before anything starts it.
pub(super) fn require_session(selected: &Selected) -> Result<()> {
    let Some(listed) = &selected.listed else {
        return Ok(());
    };
    let name = &listed.entry.name;
    if let Some(machine) = listed.elsewhere() {
        bail!(
            "{name} waits on machine {}; start it without --attach, then attach with shoal attach once it runs",
            machine.name
        );
    }
    match listed.entry.kind.starts_session() {
        true => Ok(()),
        false => bail!("{name} starts no agent session to attach"),
    }
}

pub(super) async fn started<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    entry: &QueueEntry,
) -> Result<i32> {
    let (workspace, session) =
        shoal_workers::attach::entry_session(&ctx.paths, entry, None).await?;
    sessions::attach(ctx, Some(SpaceSelector::id(&workspace)), Some(session)).await
}

#[cfg(test)]
mod tests;
