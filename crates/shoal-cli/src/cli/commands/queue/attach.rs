//! `shoal queue start --attach`.
use anyhow::{Context as _, Result, ensure};

use crate::{
    cli::{commands::sessions, context::CommandContext, leaf::Prints},
    model::{MachineEntry, QueueEntry},
};

use super::selection::Selected;
use shoal_protocol::space_names::SpaceSelector;

/// Whether starting `listed` starts an agent's session to attach to: a
/// launch's or a restore's, on another machine one whose space is recorded,
/// which the session is followed through.
pub(super) fn offered(listed: &MachineEntry) -> bool {
    listed.entry.kind.starts_session() && (listed.here || listed.entry.space().is_some())
}

/// Refuse to attach to the entry `selected` when starting it starts no
/// agent's session, such as a CI job or a command, or when it waits on
/// another machine without a space to follow, before anything starts it.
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

/// Attach to the agent the start of `entry` starts: here once its session
/// exists, or through the machine whose queue `selected` names it in.
pub(super) async fn started<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    entry: &QueueEntry,
    selected: &Selected,
) -> Result<i32> {
    let listed = selected.listed.as_ref();
    if let Some(machine) = listed.and_then(MachineEntry::elsewhere) {
        let space = (entry
            .space()
            .or_else(|| listed.and_then(|l| l.entry.space())))
        .context("the entry has no space to attach to")?;
        return sessions::attach_started(ctx, space.clone(), Some(&machine.name)).await;
    }
    let (workspace, session) =
        shoal_workers::attach::entry_session(&ctx.paths, entry, None).await?;
    sessions::attach(ctx, Some(SpaceSelector::id(&workspace)), Some(session)).await
}

#[cfg(test)]
mod tests;
