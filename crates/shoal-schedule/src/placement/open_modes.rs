//! The modes a start whose caller picks its mode may run in, as the
//! machines it fits report them, so the caller picks before placement weighs
//! the start. `docs/design/hub.md` (Policies) says why.
use shoal_protocol::{
    config::modes::ModeName,
    placement::{
        Policy,
        snapshot::{AgentStart, Launches, Machine, Mode, Request, Snapshot},
    },
};

use super::fitting::Fits;

/// Each mode, once by its name, that the start of `snapshot` may take on a
/// machine there that `policy` may place it on and that fits it in that
/// mode, in the order the machines report them: the caller's alone under
/// `local`. None for a start that names its mode, or starts no agent.
pub fn open_modes(snapshot: &Snapshot, policy: Policy) -> Vec<Mode> {
    let request = &snapshot.request;
    let Some(start) = (request.agent.as_ref()).filter(|start| start.mode.is_none()) else {
        return Vec::new();
    };
    let mut open: Vec<Mode> = Vec::new();
    let placeable = |machine: &&Machine| policy != Policy::Local || machine.id == request.caller;
    for machine in snapshot.machines.iter().filter(placeable) {
        let Some(capacity) = machine.capacity.as_ref() else {
            continue;
        };
        for mode in offered(start, capacity.launches_in(request.origin.as_deref())) {
            let known = open.iter().any(|seen| seen.name == mode.name);
            if !known && fits_in(request, start, mode, machine) {
                open.push(mode.clone());
            }
        }
    }
    open
}

/// The modes of `launches` that `start` may take: those its labels select
/// among the ones it fits, else every one it fits, as a machine's own
/// picker offers them in `shoal-spaces`' `settle::mode`.
fn offered<'a>(start: &AgentStart, launches: &'a Launches) -> Vec<&'a Mode> {
    let fitting: Vec<&Mode> = (launches.modes.iter())
        .filter(|mode| start.fit.admits(mode) && ModeName::offered_to_pick(&mode.name))
        .collect();
    let labelled: Vec<&Mode> = (fitting.iter().copied())
        .filter(|mode| (mode.label.as_ref()).is_some_and(|label| start.labels.contains(label)))
        .collect();
    match labelled.is_empty() {
        true => fitting,
        false => labelled,
    }
}

/// Whether `request` would go to `machine` with `mode` named.
fn fits_in(request: &Request, start: &AgentStart, mode: &Mode, machine: &Machine) -> bool {
    let named = Request {
        agent: Some(AgentStart {
            mode: Some(mode.name.clone()),
            ..start.clone()
        }),
        ..request.clone()
    };
    named.fitting_on(machine).is_ok()
}

#[cfg(test)]
mod tests;
