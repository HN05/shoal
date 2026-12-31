use super::{Planned, checks::Checked};
use crate::model::Space;
use shoal_core::transfer::{MoveDestination, MoveOrder};

/// None when it ends only the spaces it names.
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
        [check] => format!("Move space {}{to}", check.name()),
        _ => format!("Move {} spaces{to}", checks.len()),
    }
}

fn ending_action(heading: String, checks: &[&Checked]) -> Option<String> {
    let mut carried: Vec<&Space> = Vec::new();
    for space in checks.iter().flat_map(|check| &check.carried) {
        if !carried.iter().any(|listed| listed.id == space.id) {
            carried.push(space);
        }
    }
    if carried.is_empty() {
        return None;
    }
    let mut action = heading;
    action.push_str("\nEnds these spaces below here too, stopping their agents:");
    for space in &carried {
        action.push_str(&format!("\n  {}", described(space)));
    }
    Some(action)
}

fn described(space: &Space) -> String {
    match (&space.agent, space.space_state.agent.runs()) {
        (Some(agent), true) => format!("{} ({agent} running)", space.name),
        (Some(agent), false) => format!("{} ({agent})", space.name),
        (None, true) => format!("{} (agent running)", space.name),
        (None, false) => space.name.to_string(),
    }
}

#[cfg(test)]
mod tests;
