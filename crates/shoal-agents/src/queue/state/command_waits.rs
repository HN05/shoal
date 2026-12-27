//! The waits between the admitted commands and seed builds, which the
//! detectors' looks feed and ranking and admission read.
//! `docs/design/queue.md` gives the rules under Waits between commands.
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_schedule::{
    dependencies::{Change, Look, Present, Run},
    snapshot::{CommandRef, CommandWait},
};

use super::{
    AgentQueue, MeasuredKind, OneShot, OneShotWork, RunProcesses, RunningMeasured, oneshot_id,
};

/// An admitted command or seed build as the detectors look at it.
#[derive(Debug, Clone)]
pub struct AdmittedCommand {
    pub id: QueueEntryId,
    /// None for a seed build.
    pub space: Option<SpaceId>,
    pub label: String,
    pub run: Run,
    /// Where its processes run, once it said.
    pub processes: Option<RunProcesses>,
}

impl AgentQueue {
    /// The admitted commands and seed builds.
    pub fn admitted_commands(&self) -> Vec<AdmittedCommand> {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter_map(|(number, run)| admitted_command(oneshot_id(*number), run))
            .collect()
    }

    /// Take in the detectors' `look` at `now`, returning what it changed,
    /// and wake the dispatcher where that changes a rank or what a waiter
    /// gives back.
    pub fn take_command_look(&self, look: &Look, now: Instant) -> Vec<Change> {
        let present = present(&self.admitted_commands());
        let mut graph = self.command_waits.lock().unwrap();
        let before = graph.effects(&present);
        let changes = graph.look(look, &present, now);
        let changed = graph.effects(&present) != before;
        drop(graph);
        if changed {
            self.wake();
        }
        changes
    }

    /// Forget the waits of `command`, which ended or was cancelled.
    pub(super) fn forget_command_waits(&self, command: &QueueEntryId) {
        self.command_waits.lock().unwrap().forget(command);
    }

    /// Whether a probe of a suspected wait is open, which the CPU time of
    /// its commands settles.
    pub fn probing(&self) -> bool {
        !self.command_waits.lock().unwrap().probes().is_empty()
    }

    /// The waits that carry rank between admitted commands.
    pub fn command_waits(&self) -> Vec<CommandWait> {
        let commands = self.admitted_commands();
        let refs: HashMap<&QueueEntryId, CommandRef> = (commands.iter())
            .map(|command| {
                let named = CommandRef {
                    id: command.id.clone(),
                    space: command.space.clone(),
                    label: command.label.clone(),
                };
                (&command.id, named)
            })
            .collect();
        let effects = self
            .command_waits
            .lock()
            .unwrap()
            .effects(&present(&commands));
        (effects.carried.into_iter())
            .filter_map(|carried| {
                Some(CommandWait {
                    waiter: refs.get(&carried.waiter)?.clone(),
                    holder: refs.get(&carried.holder)?.clone(),
                    dependency: carried.dependency,
                })
            })
            .collect()
    }

    /// The running commands that give their memory back before other work
    /// of their rank, as a paused command holds them up.
    pub fn yielding_commands(&self) -> HashSet<QueueEntryId> {
        let present = present(&self.admitted_commands());
        self.command_waits
            .lock()
            .unwrap()
            .effects(&present)
            .yielding
    }

    /// Defer the further demand of each of `runs` that waits for others
    /// until those are predicted to end.
    pub(super) fn defer_waiting(&self, runs: &mut [RunningMeasured]) {
        let remaining: HashMap<QueueEntryId, Duration> = (runs.iter())
            .filter_map(|run| Some((run.id.clone(), run.runs_for?.saturating_sub(run.active))))
            .collect();
        let delays = (self.command_waits.lock().unwrap()).delays(|id| remaining.get(id).copied());
        for run in runs.iter_mut() {
            if let Some(delay) = delays.get(&run.id) {
                run.defer(*delay);
            }
        }
    }
}

/// The command or seed build `run` as ranking names it.
pub(super) fn command_ref(id: QueueEntryId, run: &OneShot) -> Option<CommandRef> {
    let OneShotWork::Measured(measured) = &run.work else {
        return None;
    };
    let label = match &measured.kind {
        MeasuredKind::Command(command) => format!("shoal run {command}"),
        MeasuredKind::SeedBuild { cache, .. } => format!("warming {cache}"),
    };
    Some(CommandRef {
        id,
        space: run.serving.as_ref().map(|serving| serving.space.clone()),
        label,
    })
}

fn admitted_command(id: QueueEntryId, run: &OneShot) -> Option<AdmittedCommand> {
    run.admitted.borrow().as_ref()?;
    let CommandRef { id, space, label } = command_ref(id, run)?;
    Some(AdmittedCommand {
        id,
        space,
        label,
        run: match run.pause_state.paused() {
            true => Run::Paused,
            false => Run::Running,
        },
        processes: run.processes.clone(),
    })
}

fn present(commands: &[AdmittedCommand]) -> Present {
    (commands.iter())
        .map(|command| (command.id.clone(), command.run))
        .collect()
}
