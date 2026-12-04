//! The CLI's side of the agents Shoal launches: picking one, and the names
//! help and completion offer.

use anyhow::{Result, ensure};

use crate::{
    agent::Agent,
    agents::{ADDED, Added},
    cli::{args::space::DesktopApp, context::Context, ui},
};
use shoal_workers::launch::desktop::{self, App};

pub(in crate::cli) use crate::agents::{installed, names};

/// The picker standing in for a missing reviewer: the agents that can
/// review, as the daemon offers them, or “No agent”, which runs no review.
pub(in crate::cli) fn pick_reviewer(ctx: &Context, options: Vec<Agent>) -> Result<Option<Agent>> {
    ensure!(ctx.interactive(), crate::agents::NO_AGENT);
    // A picker cannot run without fzf, which leaves the agent unpicked.
    if options.is_empty() || !ui::can_pick(ctx) {
        return Ok(None);
    }
    let mut choices: Vec<_> = (options.iter())
        .map(|agent| (Some(agent.clone()), agent.name()))
        .collect();
    choices.push((None, "No agent"));
    ui::pick_choice(ctx, "Agent> ", &choices)
}

/// Agent names Shoal knows without configuration, for help and completion.
pub(in crate::cli) fn builtin_names() -> Vec<String> {
    let mut names: Vec<String> = crate::ai::PROVIDERS
        .iter()
        .map(|provider| provider.name.to_owned())
        .collect();
    for Added { name, .. } in ADDED {
        if !names.iter().any(|known| known == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

pub(in crate::cli) fn app(name: DesktopApp) -> &'static App {
    match name {
        DesktopApp::Claude => &desktop::CLAUDE,
        DesktopApp::Codex => &desktop::CODEX_APP,
        DesktopApp::T3 => &desktop::T3,
    }
}

#[cfg(test)]
mod tests;
