//! Look for waits between the admitted commands every
//! [`LOOK_EVERY`]: in the kernel's table of file locks where the platform
//! keeps one, and in commands that stall beside a paused command of their
//! workspace. The queue's waits take in each look. `docs/design/queue.md`
//! gives the rules under Waits between commands.
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_schedule::dependencies::{
    Change, Command, Cpu, LOOK_EVERY, Look, Reading, Resource, Sighting, Source, Strength, Wait,
};

use crate::Agents;
use crate::log;
use crate::process::{identity, locks, usage};
use crate::queue::state::{AdmittedCommand, RunProcesses};

mod stalls;
use stalls::Progress;

pub async fn run(agents: Arc<Agents>) {
    let mut progress = Progress::default();
    // Logged once until looking works again.
    let mut failing = false;
    loop {
        let looked = agents.look_for_command_waits(&mut progress);
        match agents.slow_record.pass("command waits", looked).await {
            Ok(()) => failing = false,
            Err(error) if !std::mem::replace(&mut failing, true) => {
                log!("command waits: {error:#}");
            }
            Err(_) => {}
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

impl Agents {
    /// Look once and take the look in. A source that fails to read is left
    /// out of it, so its waits end, and its error returns once the look is
    /// taken in.
    async fn look_for_command_waits(&self, progress: &mut Progress) -> Result<()> {
        let commands = self.agent_queue.admitted_commands();
        let (contended, unread) = match tokio::task::spawn_blocking(locks::contended).await? {
            Ok(contended) => (contended, None),
            Err(error) => (None, Some(error)),
        };
        let probing = self.agent_queue.probing();
        let (processes, unscanned) = match scans(&commands, contended.as_deref(), probing) {
            true => match self.command_processes(&commands).await {
                Ok(processes) => (processes, None),
                Err(error) => (Vec::new(), Some(error)),
            },
            false => (Vec::new(), None),
        };
        let previous = std::mem::take(progress);
        let looked = tokio::task::spawn_blocking(move || {
            let (look, progress) = look(&commands, &processes, contended.as_deref(), &previous);
            (look, progress, commands)
        });
        let (look, next, commands) = looked.await?;
        *progress = next;
        let changes = (self.agent_queue).take_command_look(&look, Instant::now());
        let labels: HashMap<&QueueEntryId, &str> = (commands.iter())
            .map(|command| (&command.id, command.label.as_str()))
            .collect();
        for change in changes {
            log!("command waits: {}", described(&change, &labels));
        }
        match unread.or(unscanned) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The processes of each of `commands`: those carrying its execution's
    /// marker, else those below its child, or its seed build's step's
    /// process group. A process two commands share is the innermost's: a
    /// `shoal run` inside another runs as an execution of its own.
    async fn command_processes(
        &self,
        commands: &[AdmittedCommand],
    ) -> Result<Vec<(Command, identity::Identity)>> {
        let executions: HashMap<ExecutionId, &Command> = (commands.iter())
            .filter_map(|command| match &command.processes {
                Some(RunProcesses::Execution(execution)) => Some((execution.clone(), &command.id)),
                _ => None,
            })
            .collect();
        let marked = (self.inventories)
            .scan_executions(executions.keys().cloned().collect())
            .await?;
        let mut owned: Vec<(Command, identity::Identity)> = (marked.into_iter())
            .filter_map(|(execution, process)| {
                Some(((*executions.get(&execution)?).clone(), process))
            })
            .collect();
        let state = self.store.state();
        for (execution, command) in &executions {
            let Some(child) =
                shoal_store::find_execution(&state, execution)?.and_then(|run| run.child)
            else {
                continue;
            };
            if identity::alive(&child)? {
                let tree = identity::tree_processes(child.pid).unwrap_or_default();
                owned.extend(
                    tree.into_iter()
                        .map(|process| ((*command).clone(), process)),
                );
            }
        }
        for command in commands {
            if let Some(RunProcesses::Group(group)) = command.processes {
                let members = identity::group_processes(group).unwrap_or_default();
                owned.extend(
                    members
                        .into_iter()
                        .map(|process| (command.id.clone(), process)),
                );
            }
        }
        let mut seen = HashSet::new();
        owned.retain(|(_, process)| seen.insert(process.pid));
        Ok(owned)
    }
}

/// Whether a look of `commands` scans their processes, whose markers cost
/// to read: only for a `contended` lock, a command that may stall behind
/// another, or a probe, which needs both commands' CPU time.
fn scans(
    commands: &[AdmittedCommand],
    contended: Option<&[locks::Contended]>,
    probing: bool,
) -> bool {
    let contending = contended.is_some_and(|contended| !contended.is_empty());
    commands.len() > 1 && (contending || probing || stalls::possible(commands))
}

/// What one look finds of `commands`, whose processes are `processes`, and
/// the CPU time it read for the next look to compare with: the waits on
/// the `contended` locks where the platform keeps a table of them, and the
/// stalls since `previous`.
fn look(
    commands: &[AdmittedCommand],
    processes: &[(Command, identity::Identity)],
    contended: Option<&[locks::Contended]>,
    previous: &Progress,
) -> (Look, Progress) {
    let mut readings = Vec::new();
    if let Some(contended) = contended {
        let sightings = lock_sightings(contended, processes, |process| {
            identity::alive(process).unwrap_or(false)
        });
        readings.push(Reading {
            source: Source::FileLocks,
            sightings,
        });
    }
    let cpu = |pid: u32| {
        usage::read(pid)
            .ok()
            .flatten()
            .map(|reading| reading.total())
    };
    let progress = Progress::read(processes, cpu);
    let cpu = previous.compare(&progress);
    let stalled = (cpu.iter())
        .filter(|(_, cpu)| **cpu == Cpu::Idle)
        .map(|(command, _)| command.clone())
        .collect();
    readings.push(Reading {
        source: Source::Stall,
        sightings: stalls::suspected(commands, &stalled),
    });
    let look = Look { readings, cpu };
    (look, progress)
}

/// The waits `contended` shows between the commands that own
/// `processes`: each command blocked on a lock another holds. A process
/// that no longer lives, as `alive` says, may have had its PID taken by
/// another since, so it counts for none.
fn lock_sightings(
    contended: &[locks::Contended],
    processes: &[(Command, identity::Identity)],
    alive: impl Fn(&identity::Identity) -> bool,
) -> Vec<Sighting> {
    let owners: HashMap<u32, (&Command, &identity::Identity)> = (processes.iter())
        .map(|(command, process)| (process.pid, (command, process)))
        .collect();
    let owner = |pid: &u32| {
        let (command, process) = owners.get(pid)?;
        alive(process).then_some(*command)
    };
    let mut sightings = Vec::new();
    for lock in contended {
        let holders: Vec<&Command> = lock.holders.iter().filter_map(owner).collect();
        for waiter in lock.waiters.iter().filter_map(owner) {
            for holder in holders.iter().filter(|holder| **holder != waiter) {
                let sighting = Sighting {
                    waiter: waiter.clone(),
                    holder: (*holder).clone(),
                    resource: Resource::FileLock {
                        device: lock.device.clone(),
                        inode: lock.inode,
                    },
                };
                if !sightings.contains(&sighting) {
                    sightings.push(sighting);
                }
            }
        }
    }
    sightings
}

/// `change` for the log, naming each command by its label.
fn described(change: &Change, labels: &HashMap<&QueueEntryId, &str>) -> String {
    let name = |id: &QueueEntryId| {
        labels
            .get(id)
            .map_or_else(|| id.to_string(), |label| label.to_string())
    };
    let pair =
        |(waiter, holder): &(Command, Command)| format!("{} on {}", name(waiter), name(holder));
    let wait = |wait: &Wait| {
        let evidence = match (wait.strength(), &wait.resource) {
            (Strength::Confirmed, Resource::FileLock { device, inode }) => {
                format!("blocked on the file lock of {device}:{inode}")
            }
            (Strength::Confirmed, Resource::Unknown) => "blocked".into(),
            (Strength::Suspected, _) => "suspected, as it stalled beside it".into(),
        };
        format!(
            "{} waits for {}, {evidence}",
            name(&wait.waiter),
            name(&wait.holder)
        )
    };
    match change {
        Change::Seen(seen) => wait(seen),
        Change::Ended(ended) => format!(
            "{} no longer waits for {}",
            name(&ended.waiter),
            name(&ended.holder)
        ),
        Change::Lapsed(lapsed) => format!("the suspicion that {} lapsed", wait(lapsed)),
        Change::Probing(probe) => format!(
            "probing whether {} waits for {}: it ranks with it until the probe ends",
            name(&probe.waiter),
            name(&probe.holder)
        ),
        Change::Corroborated(probed) => {
            format!(
                "the probe of {} found it moving once its holder ran",
                pair(probed)
            )
        }
        Change::Refuted(probed) => format!(
            "the probe of {} found its holder idle, so resuming it frees nothing",
            pair(probed)
        ),
        Change::Outlasted(probed) => {
            format!(
                "the probe of {} lasted as long as its suspicion",
                pair(probed)
            )
        }
        Change::Untested(probed) => format!("the probe of {} ended before both ran", pair(probed)),
        Change::Cycle(cycle) => {
            let names: Vec<String> = cycle.iter().map(name).collect();
            format!(
                "{} wait for each other, so none gives way or gets a probe",
                names.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests;
