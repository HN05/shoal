//! What holds each machine's memory, as `shoal queue` lists it: how
//! admission counted the machine's memory, then the builds running there.
use shoal_protocol::model::{MachineLoad, Queues, RunningBuild};

use super::{SpaceNumbers, running_build_lines};
use crate::{cli::output::Palette, client::output::queue::memory::memory_account_lines};

/// A section for each machine of `queues`, naming the machine where it
/// lists more than one, or another machine's builds.
pub fn machine_load_lines(
    queues: &Queues,
    numbers: &SpaceNumbers,
    palette: Palette,
) -> Vec<String> {
    let named = queues.loads.len() > 1 || queues.running.iter().any(RunningBuild::elsewhere);
    if queues.loads.is_empty() {
        let running: Vec<&RunningBuild> = queues.running.iter().collect();
        return running_build_lines("Running".into(), &running, numbers, palette);
    }
    let mut lines = Vec::new();
    for load in &queues.loads {
        let on = (load.machine.as_ref())
            .filter(|_| named)
            .map(|machine| format!(" on {}", machine.name))
            .unwrap_or_default();
        if let Some(account) = &load.memory {
            lines.push(format!("Memory{on}, read {}", account.at.local_minutes()));
            lines.extend(
                (memory_account_lines(account).into_iter()).map(|line| format!("  {line}")),
            );
        }
        let running: Vec<&RunningBuild> = (queues.running.iter())
            .filter(|build| runs_on(build, load))
            .collect();
        lines.extend(running_build_lines(
            format!("Running{on}"),
            &running,
            numbers,
            palette,
        ));
    }
    lines
}

/// Whether `build` runs on the machine of `load`.
fn runs_on(build: &RunningBuild, load: &MachineLoad) -> bool {
    match (&build.machine, load.here) {
        (None, here) => here,
        (Some(machine), false) => (load.machine.as_ref()).is_some_and(|load| load.id == machine.id),
        (Some(_), true) => false,
    }
}

#[cfg(test)]
mod tests;
