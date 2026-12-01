//! How the caller of a settled start runs or attaches to its agent, which
//! the daemon decides from what the caller's terminal reports.
//! `docs/design/spaces.md` (What the CLI keeps) describes the split.
use anyhow::Result;
use shoal_protocol::launches::placing::Placing;

use super::{Round, reads};
use crate::{
    agent::Agent,
    config::{Effective, modes::ModeName},
    scope::Requester,
};
use shoal_core::launches::placing::{Start, placing};

/// Placed from the launch as its caller sent it, which names the machine
/// it asked for rather than one its blockers route it to. An agent the
/// caller runs must be installed on the caller's search path.
pub(super) fn settled_placing(
    settings: &Effective,
    (mode, agent): (&ModeName, Option<&Agent>),
    issue_linked: bool,
    round: &Round<'_>,
) -> Result<Placing> {
    let start = Start {
        launch: round.given,
        mode,
        agent,
        issue_linked,
    };
    let terminal = &round.dialogue.terminal;
    let placed = placing(
        settings,
        terminal,
        start,
        round.caller.starts_in_its_terminal(),
    )?;
    if placed.attach.is_some()
        && let Some(agent) = agent
        && let Some(path) = reads::caller_path(round.given)
    {
        let launcher = shoal_core::terminal::hosts::launcher_program_for(settings, terminal);
        crate::agents::ensure_installed_on(agent, settings, launcher, &path)?;
    }
    Ok(placed)
}
