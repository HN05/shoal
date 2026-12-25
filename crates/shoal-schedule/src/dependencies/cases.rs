//! Scenarios of waits between commands as the detectors report them, look
//! by look, each with what it asks of ranking and admission at its end.
//! This crate's tests check each; booking and replay take them as cases.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use shoal_protocol::rank::Dependency;

use super::{
    Change, Command, Cpu, Graph, Look, PROBE, Present, Reading, Resource, Run, SUSPICION, Sighting,
    Source,
};

pub struct Case {
    pub name: &'static str,
    pub steps: Vec<Step>,
    /// The waits that carry rank after the last step, waiter first.
    pub carried: Vec<(Command, Command, Dependency)>,
    pub yielding: Vec<Command>,
}

/// One look, `after` the one before it, of the commands `present` then.
pub struct Step {
    pub after: Duration,
    pub present: Present,
    pub look: Look,
}

impl Case {
    /// The graph once every step's look, from `start`, with the commands
    /// present at the last and every change on the way.
    pub fn replay(&self, start: Instant) -> (Graph, Present, Vec<Change>) {
        let mut graph = Graph::default();
        let mut now = start;
        let mut changes = Vec::new();
        let mut present = Present::new();
        for step in &self.steps {
            now += step.after;
            present = step.present.clone();
            changes.extend(graph.look(&step.look, &present, now));
        }
        (graph, present, changes)
    }
}

/// The build directory lock Cargo takes.
pub fn build_lock() -> Resource {
    Resource::FileLock {
        device: "00:26".into(),
        inode: 259,
    }
}

pub fn sighting(waiter: &str, holder: &str, resource: Resource) -> Sighting {
    Sighting {
        waiter: waiter.into(),
        holder: holder.into(),
        resource,
    }
}

pub fn present(commands: &[(&str, Run)]) -> Present {
    (commands.iter())
        .map(|(id, run)| ((*id).into(), *run))
        .collect()
}

/// A look whose file lock table shows `locks` and whose stall detector
/// suspects `stalls`, and which measured the `cpu` time of commands.
pub fn look(locks: &[Sighting], stalls: &[Sighting], cpu: &[(&str, Cpu)]) -> Look {
    Look {
        readings: vec![
            Reading {
                source: Source::FileLocks,
                sightings: locks.to_vec(),
            },
            Reading {
                source: Source::Stall,
                sightings: stalls.to_vec(),
            },
        ],
        cpu: measured(cpu),
    }
}

/// A look on a platform without a file lock table.
pub fn look_without_locks(stalls: &[Sighting], cpu: &[(&str, Cpu)]) -> Look {
    Look {
        readings: vec![Reading {
            source: Source::Stall,
            sightings: stalls.to_vec(),
        }],
        cpu: measured(cpu),
    }
}

fn measured(cpu: &[(&str, Cpu)]) -> HashMap<Command, Cpu> {
    (cpu.iter()).map(|(id, cpu)| ((*id).into(), *cpu)).collect()
}

fn step(after: Duration, present: Present, look: Look) -> Step {
    Step {
        after,
        present,
        look,
    }
}

fn lock(waiter: &str, holder: &str) -> (Command, Command, Dependency) {
    (waiter.into(), holder.into(), Dependency::Lock)
}

const AT_ONCE: Duration = Duration::ZERO;
const LOOK: Duration = super::LOOK_EVERY;

pub fn all() -> Vec<Case> {
    use Cpu::{Idle, Used};
    use Run::{Paused, Running};
    let doctest_lint = || sighting("lint", "doctest", build_lock());
    vec![
        // #5534: Shoal paused doctest, which held the build directory lock,
        // then admitted lint, which blocks on it.
        Case {
            name: "frozen lower-ranked holder",
            steps: vec![step(
                AT_ONCE,
                present(&[("doctest", Paused), ("lint", Running)]),
                look(&[doctest_lint()], &[], &[]),
            )],
            carried: vec![lock("lint", "doctest")],
            yielding: vec!["lint".into()],
        },
        Case {
            name: "two commands of one workspace contend for a lock",
            steps: vec![step(
                AT_ONCE,
                present(&[("doctest", Running), ("lint", Running)]),
                look(&[doctest_lint()], &[], &[("doctest", Used), ("lint", Idle)]),
            )],
            carried: vec![lock("lint", "doctest")],
            yielding: Vec::new(),
        },
        Case {
            name: "the lock clears",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look(&[doctest_lint()], &[], &[]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look(&[], &[], &[("lint", Used)]),
                ),
            ],
            carried: Vec::new(),
            yielding: Vec::new(),
        },
        Case {
            name: "the holder ends and its PID names another process",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[doctest_lint()], &[], &[]),
                ),
                step(
                    LOOK,
                    present(&[("lint", Running)]),
                    look(&[], &[], &[("lint", Used)]),
                ),
            ],
            carried: Vec::new(),
            yielding: Vec::new(),
        },
        Case {
            name: "waits pass through a chain",
            steps: vec![step(
                AT_ONCE,
                present(&[("test", Running), ("lint", Running), ("doctest", Paused)]),
                look(
                    &[sighting("test", "lint", build_lock()), doctest_lint()],
                    &[],
                    &[],
                ),
            )],
            carried: vec![lock("test", "lint"), lock("lint", "doctest")],
            yielding: vec!["test".into(), "lint".into()],
        },
        Case {
            name: "commands wait for each other",
            steps: vec![step(
                AT_ONCE,
                present(&[("lint", Running), ("doctest", Paused)]),
                look(
                    &[
                        doctest_lint(),
                        sighting("doctest", "lint", Resource::Unknown),
                    ],
                    &[],
                    &[],
                ),
            )],
            carried: vec![lock("lint", "doctest"), lock("doctest", "lint")],
            yielding: Vec::new(),
        },
        // Without a lock table, a stalled command only suspects the paused
        // one beside it, and a probe resumes that one to test it.
        Case {
            name: "a platform without direct observations probes",
            steps: vec![step(
                AT_ONCE,
                present(&[("doctest", Paused), ("lint", Running)]),
                look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]),
            )],
            carried: vec![("lint".into(), "doctest".into(), Dependency::Probe)],
            yielding: Vec::new(),
        },
        // The holder released what its waiter waited for once resumed, so
        // it keeps ranking with the waiter while the suspicion lasts.
        Case {
            name: "a probe corroborates a suspicion",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Used)]),
                ),
                step(
                    PROBE,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Used)]),
                ),
            ],
            carried: vec![("lint".into(), "doctest".into(), Dependency::Probe)],
            yielding: Vec::new(),
        },
        // A holder still working on what its waiter waits for keeps its
        // probe, until the suspicion lapses.
        Case {
            name: "a working holder keeps its probe",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Idle)]),
                ),
                step(
                    PROBE,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Idle)]),
                ),
            ],
            carried: vec![("lint".into(), "doctest".into(), Dependency::Probe)],
            yielding: Vec::new(),
        },
        // The stalled command waited on something else, and the suspected
        // holder had nothing left to do: it runs idle beside the still
        // waiter, so the guess goes.
        Case {
            name: "a probe refutes a false inference",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look(&[], &[], &[("doctest", Idle), ("lint", Idle)]),
                ),
                step(
                    PROBE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
            ],
            carried: Vec::new(),
            yielding: Vec::new(),
        },
        // A false inference beside a holder with work of its own costs one
        // probe as long as the suspicion, then rests.
        Case {
            name: "a false inference beside a working holder outlasts its probe",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Idle)]),
                ),
                step(
                    SUSPICION,
                    present(&[("doctest", Running), ("lint", Running)]),
                    look_without_locks(&[], &[("doctest", Used), ("lint", Idle)]),
                ),
                step(
                    LOOK,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look_without_locks(&[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
            ],
            carried: Vec::new(),
            yielding: Vec::new(),
        },
        // A suspicion seen again and again probes once, and lapses.
        Case {
            name: "a suspicion lapses",
            steps: vec![
                step(
                    AT_ONCE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    PROBE,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
                step(
                    SUSPICION,
                    present(&[("doctest", Paused), ("lint", Running)]),
                    look(&[], &[sighting("lint", "doctest", Resource::Unknown)], &[]),
                ),
            ],
            carried: Vec::new(),
            yielding: Vec::new(),
        },
        // A confirmed wait covers a suspicion of the same pair.
        Case {
            name: "an observation outranks an inference",
            steps: vec![step(
                AT_ONCE,
                present(&[("doctest", Paused), ("lint", Running)]),
                look(
                    &[doctest_lint()],
                    &[sighting("lint", "doctest", Resource::Unknown)],
                    &[],
                ),
            )],
            carried: vec![lock("lint", "doctest")],
            yielding: vec!["lint".into()],
        },
    ]
}
