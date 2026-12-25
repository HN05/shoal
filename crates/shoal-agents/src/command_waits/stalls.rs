//! Commands that stall: a running command that used no CPU time between
//! two looks while a command of its workspace stays paused. Neither a
//! stall nor a shared workspace shows that it waits for that command, so
//! the wait is only suspected, for a probe to test.
use std::collections::{HashMap, HashSet};

use shoal_schedule::dependencies::{Command, Cpu, Resource, Run, Sighting};

use crate::process::identity::Identity;
use crate::queue::state::AdmittedCommand;

/// The CPU time each command's processes had used at one look.
#[derive(Debug, Default)]
pub(super) struct Progress {
    /// By each process's PID and birth, so a PID taken by another process
    /// since counts as a new process.
    cpu: HashMap<(u32, String), (Command, u64)>,
    commands: HashSet<Command>,
}

impl Progress {
    /// The CPU time of `processes` now, as `cpu` reads each one's, none for
    /// one that ended.
    pub(super) fn read(
        processes: &[(Command, Identity)],
        cpu: impl Fn(u32) -> Option<u64>,
    ) -> Self {
        let mut progress = Self::default();
        for (command, process) in processes {
            if let Some(used) = cpu(process.pid) {
                progress.commands.insert(command.clone());
                let key = (process.pid, process.birth.clone());
                progress.cpu.insert(key, (command.clone(), used));
            }
        }
        progress
    }

    /// Whether each command both looks read used CPU time by `now`: one
    /// of its processes did or started since.
    pub(super) fn compare(&self, now: &Self) -> HashMap<Command, Cpu> {
        let used: HashSet<&Command> = (now.cpu.iter())
            .filter(|(key, (_, used))| self.cpu.get(*key).is_none_or(|(_, before)| used > before))
            .map(|(_, (command, _))| command)
            .collect();
        (now.commands.iter())
            .filter(|command| self.commands.contains(*command))
            .map(|command| {
                let cpu = match used.contains(command) {
                    true => Cpu::Used,
                    false => Cpu::Idle,
                };
                (command.clone(), cpu)
            })
            .collect()
    }
}

/// Whether one of `commands` may stall behind another: it runs while a
/// command of its workspace is paused.
pub(super) fn possible(commands: &[AdmittedCommand]) -> bool {
    !suspected(
        commands,
        &commands.iter().map(|command| command.id.clone()).collect(),
    )
    .is_empty()
}

/// The waits the `stalled` commands are suspected of: each running one on
/// every paused command of its workspace.
pub(super) fn suspected(commands: &[AdmittedCommand], stalled: &HashSet<Command>) -> Vec<Sighting> {
    let paused = (commands.iter()).filter(|command| command.run == Run::Paused);
    let mut sightings = Vec::new();
    for waiter in commands
        .iter()
        .filter(|command| command.run == Run::Running)
    {
        let Some(space) = waiter
            .space
            .as_ref()
            .filter(|_| stalled.contains(&waiter.id))
        else {
            continue;
        };
        let beside = paused
            .clone()
            .filter(|holder| holder.space.as_ref() == Some(space));
        sightings.extend(beside.map(|holder| Sighting {
            waiter: waiter.id.clone(),
            holder: holder.id.clone(),
            resource: Resource::Unknown,
        }));
    }
    sightings
}

#[cfg(test)]
mod tests;
