//! `shoal queue start --attach`.
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::hub::Machine;

use crate::{
    cli::{commands::sessions, context::CommandContext, leaf::Prints},
    model::{MachineEntry, QueueEntry},
};

use super::selection::Selected;
use shoal_protocol::space_names::SpaceSelector;

/// Whether starting `listed` starts an agent's session to attach to: a
/// launch's or a restore's. Another machine's start is followed on the
/// machine that runs its space, so its space must be recorded.
pub(super) fn offered(listed: &MachineEntry) -> bool {
    listed.entry.kind.starts_session() && (listed.here || listed.entry.space().is_some())
}

/// Refuse to attach to the entry `selected` when starting it starts no
/// agent's session, such as a CI job or a command, or when another machine
/// has not recorded the space it starts in, before anything starts it.
pub(super) fn require_session(selected: &Selected) -> Result<()> {
    let Some(listed) = &selected.listed else {
        return Ok(());
    };
    let name = &listed.entry.name;
    ensure!(
        listed.entry.kind.starts_session(),
        "{name} starts no agent session to attach"
    );
    if let Some(machine) = listed.elsewhere() {
        ensure!(
            listed.entry.space().is_some(),
            "{name} on machine {} has no space recorded yet; start it without --attach, then shoal attach attaches once it runs",
            machine.name
        );
    }
    Ok(())
}

/// Attach to the agent the start of `entry` started: here once its session
/// exists, or on the other machine whose queue `selected` found it in.
pub(super) async fn started<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    entry: &QueueEntry,
    selected: &Selected,
) -> Result<i32> {
    let listed = selected.listed.as_ref();
    if let Some(machine) = listed.and_then(MachineEntry::elsewhere) {
        return started_elsewhere(ctx, entry, listed, machine).await;
    }
    let (workspace, session) =
        shoal_workers::attach::entry_session(&ctx.paths, entry, None).await?;
    sessions::attach(ctx, Some(SpaceSelector::id(&workspace)), Some(session)).await
}

/// Attach to the agent the start of `entry` started on `machine`, which
/// waits for it as `entry_session` waits here, through the space it starts
/// in.
async fn started_elsewhere<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    entry: &QueueEntry,
    listed: Option<&MachineEntry>,
    machine: &Machine,
) -> Result<i32> {
    let space = (entry
        .space()
        .or_else(|| listed.and_then(|listed| listed.entry.space())))
    .with_context(|| {
        format!(
            "{} has no space recorded on machine {}",
            entry.name, machine.name
        )
    })?;
    sessions::attach_started_entry(ctx, space.clone(), &machine.name, entry.clone()).await
}

#[cfg(test)]
mod tests;
