use crate::update::HOMEBREW_UPGRADE;
use shoal_protocol::hub::rollouts::{Rollout, Stage, StageEnd};

pub(in crate::cli::commands) fn stage_text(stage: &Stage) -> String {
    match stage {
        Stage::Staging => "staging".into(),
        Stage::Staged => "staged".into(),
        Stage::Upgrade => format!("waits for {HOMEBREW_UPGRADE}"),
        Stage::Failed { error } => format!("failed: {error}"),
        Stage::WontFollow { why } => format!("won't follow: {why}"),
        Stage::CantRead { state } => format!("can't read its state at version {state}"),
        Stage::Runs => "runs it".into(),
    }
}

pub(in crate::cli::commands) fn rollout_line(rollout: &Rollout, running: &str) -> String {
    let target = &rollout.target;
    match &rollout.end {
        None => format!("Rolling Shoal {target} out from {running}; each machine stages it first"),
        Some(StageEnd::Switch) => {
            format!("Switching the network from Shoal {running} to {target}")
        }
        Some(StageEnd::Switched { .. }) => {
            format!("Switched to Shoal {target}; waiting for the other machines to run it")
        }
        Some(StageEnd::Cancelled { name, stage, .. }) => format!(
            "Stopped rolling Shoal {target} out before any machine switched: {name} {}",
            stage_text(stage)
        ),
    }
}

pub(in crate::cli::commands) fn machine_lines(rollout: &Rollout) -> Vec<String> {
    let width = (rollout.machines.iter())
        .map(|machine| machine.name.chars().count())
        .max()
        .unwrap_or(0);
    (rollout.machines.iter())
        .map(|machine| {
            let hub = if machine.hub { " (hub)" } else { "" };
            let name = format!("{}{hub}", machine.name);
            format!(
                "  {name:<width$}  {}",
                stage_text(&machine.stage),
                width = width + 6
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
