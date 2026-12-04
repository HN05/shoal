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
use shoal_core::launches::placing::{Calling, Start, leaves, placing};

/// Placed from the launch as its caller sent it. An agent the caller runs
/// must be installed on the caller's search path. A launch another machine
/// forwarded here starts its agent here in the background, whatever that
/// machine's caller can run.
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
    let starts_in_its_terminal = round.caller.starts_in_its_terminal();
    let forwarded = round.given.forwarded.is_some();
    let background_refused = (leaves(terminal, starts_in_its_terminal) && !forwarded)
        .then(|| background_refused(settings, round))
        .flatten();
    let calling = Calling {
        terminal,
        starts_in_its_terminal,
        background_refused: background_refused.as_deref(),
    };
    let placed = placing(settings, calling, start)?;
    if placed.attach.is_some()
        && let Some(agent) = agent
    {
        ensure_installed_for_caller(settings, agent, round)?;
    }
    Ok(placed)
}

/// Why no host the daemon reaches would start the agent of `round`'s launch
/// in the background, from the place its caller's terminal runs in, which
/// the launch records.
fn background_refused(settings: &Effective, round: &Round<'_>) -> Option<String> {
    let env = round.given.env.clone().unwrap_or_default();
    let refused =
        shoal_core::terminal::queued::ensure_queued_background(settings, &env, round.inherited)
            .err();
    refused.map(|refused| format!("{refused:#}"))
}

/// Refuse an agent the caller runs whose programs, its session host's
/// among them, the caller's search path lacks.
fn ensure_installed_for_caller(
    settings: &Effective,
    agent: &Agent,
    round: &Round<'_>,
) -> Result<()> {
    let Some(path) = reads::caller_path(round.given) else {
        return Ok(());
    };
    let terminal = &round.dialogue.terminal;
    let launcher = shoal_core::terminal::hosts::launcher_program_for(settings, terminal);
    crate::agents::ensure_installed_on(agent, settings, launcher, &path)
}

/// Whether the existing workspace a start goes into links an issue, which
/// prompts its agent where the launch names nothing to start on.
pub(super) fn links_issue(workspace: Option<&crate::model::Workspace>) -> bool {
    workspace.is_some_and(|workspace| workspace.links.issue().is_some())
}
