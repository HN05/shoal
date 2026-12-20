use super::{Planned, checks::Checked};
use crate::model::{Space, SpaceHold};
use shoal_core::transfer::{MoveDestination, MoveOrder};
use shoal_ids::space_ids::SpaceId;

/// None when it ends only the spaces it names and releases no holds.
pub(super) fn question(order: &MoveOrder, planned: &[Planned]) -> Option<String> {
    let checks: Vec<&Checked> = (planned.iter())
        .filter_map(|planned| match planned {
            Planned::Ending { checked, .. } => Some(checked),
            Planned::Copied { .. } | Planned::Removed { .. } => None,
        })
        .collect();
    ending_action(heading(order, &checks), &checks)
}

fn heading(order: &MoveOrder, checks: &[&Checked]) -> String {
    let to = match (
        &order.destination,
        super::packages::other_machine(&order.destination),
    ) {
        (_, Some(machine)) => format!(" to {machine}"),
        (MoveDestination::File { path } | MoveDestination::Directory { path }, None) => {
            format!(" to {}", path.display())
        }
        _ => String::new(),
    };
    match checks {
        [check] => format!("Move {}{to}", label(check)),
        _ => format!("Move {} spaces{to}", checks.len()),
    }
}

fn label(check: &Checked) -> String {
    format!("{} {}", kind(&check.check.space), check.name())
}

fn kind(space: &Space) -> &'static str {
    match space.worktree() {
        Some(_) => "workspace",
        None => "chat",
    }
}

fn ending_action(heading: String, checks: &[&Checked]) -> Option<String> {
    let mut carried: Vec<&Space> = Vec::new();
    for space in checks.iter().flat_map(|check| &check.carried) {
        if !carried.iter().any(|listed| listed.id == space.id) {
            carried.push(space);
        }
    }
    let own = (checks.iter()).map(|check| (check.id(), check.name().as_str(), check.own_holds()));
    let below = (carried.iter()).map(|space| (&space.id, space.name.as_str(), &space.holds[..]));
    let mut held: Vec<(&SpaceId, &str, &[SpaceHold])> = Vec::new();
    for space in own.chain(below) {
        if !space.2.is_empty() && !held.iter().any(|listed| listed.0 == space.0) {
            held.push(space);
        }
    }
    if carried.is_empty() && held.is_empty() {
        return None;
    }
    let mut action = heading;
    if !carried.is_empty() {
        action.push_str("\nEnds these spaces below here too, stopping their agents:");
        for space in &carried {
            action.push_str(&format!("\n  {} ({})", space.name, described(space)));
        }
    }
    if !held.is_empty() {
        action.push_str("\nRemoves the spaces here and releases these holds:");
    }
    for (_, name, holds) in &held {
        for hold in *holds {
            action.push_str("\n  ");
            if checks.len() > 1 || held.len() > 1 {
                action.push_str(&format!("{name}: "));
            }
            action.push_str(&hold.name);
            if let Some(reason) = &hold.reason {
                action.push_str(&format!(" ({reason})"));
            }
        }
    }
    Some(action)
}

fn described(space: &Space) -> String {
    let label = kind(space);
    let agent = match (&space.agent, space.space_state.agent.runs()) {
        (Some(agent), true) => Some(format!("{agent} running")),
        (Some(agent), false) => Some(agent.to_string()),
        (None, true) => Some("agent running".to_owned()),
        (None, false) => None,
    };
    match agent {
        Some(agent) => format!("{label}, {agent}"),
        None => label.to_owned(),
    }
}

#[cfg(test)]
mod tests;
