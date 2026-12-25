//! What the waits ask of ranking and admission: whose rank a holder takes,
//! which waiters give their memory back first, and how long each waiter's
//! further demand waits.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_protocol::rank::Dependency;

use super::{Command, Graph, Present, Run, Strength, Wait, holders};

/// A wait that carries its waiter's rank to its holder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Carried {
    pub waiter: Command,
    pub holder: Command,
    pub dependency: Dependency,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    /// Each confirmed wait and each probe, once per pair. A suspicion
    /// outside a probe carries nothing.
    pub carried: Vec<Carried>,
    /// The running waiters that give their memory back before other work
    /// of their rank: a paused command holds them up, directly or through
    /// the commands they wait for, so their memory serves nothing until it
    /// resumes. Only confirmed waits count, and a cycle yields nothing.
    pub yielding: HashSet<Command>,
}

impl Graph {
    /// What the waits between the `present` commands ask of ranking and
    /// admission.
    pub fn effects(&self, present: &Present) -> Effects {
        let mut carried: Vec<Carried> = Vec::new();
        let confirmed: Vec<&Wait> = (self.waits.iter())
            .filter(|wait| wait.strength() == Strength::Confirmed)
            .collect();
        for wait in &confirmed {
            push_once(
                &mut carried,
                wait.waiter.clone(),
                wait.holder.clone(),
                Dependency::Lock,
            );
        }
        for probe in &self.probes {
            push_once(
                &mut carried,
                probe.waiter.clone(),
                probe.holder.clone(),
                Dependency::Probe,
            );
        }
        let in_cycle: HashSet<Command> = cycles(&self.waits).into_iter().flatten().collect();
        let confirmed: Vec<Wait> = confirmed.into_iter().cloned().collect();
        let holders = holders(&confirmed);
        let yielding = (holders.keys())
            .filter(|waiter| present.get(**waiter) == Some(&Run::Running))
            .filter(|waiter| !in_cycle.contains(**waiter))
            .filter(|waiter| holds_up(waiter, &holders, present))
            .map(|waiter| (*waiter).clone())
            .collect();
        Effects { carried, yielding }
    }

    /// How long each waiter's further demand waits: until the commands it
    /// waits for, and those they wait for, are predicted to end, as
    /// `remaining` predicts each, at the longest over its holders. A
    /// waiter is left out where a holder's end is unknown or a cycle has no
    /// end, so its demand counts as it would without the wait.
    pub fn delays(
        &self,
        remaining: impl Fn(&Command) -> Option<Duration>,
    ) -> HashMap<Command, Duration> {
        let holders = holders(&self.waits);
        let mut delays = HashMap::new();
        for waiter in holders.keys() {
            let mut visiting = HashSet::new();
            if let Some(delay) = delay(waiter, &holders, &remaining, &mut visiting) {
                delays.insert((*waiter).clone(), delay);
            }
        }
        delays
    }
}

fn push_once(carried: &mut Vec<Carried>, waiter: Command, holder: Command, dependency: Dependency) {
    if !(carried.iter()).any(|carried| carried.waiter == waiter && carried.holder == holder) {
        carried.push(Carried {
            waiter,
            holder,
            dependency,
        });
    }
}

/// Whether a paused command is among those `waiter` waits for, directly or
/// through others.
fn holds_up(
    waiter: &Command,
    holders: &HashMap<&Command, Vec<&Command>>,
    present: &Present,
) -> bool {
    let mut seen: HashSet<&Command> = HashSet::new();
    let mut next: Vec<&Command> = holders.get(waiter).cloned().unwrap_or_default();
    while let Some(holder) = next.pop() {
        if !seen.insert(holder) {
            continue;
        }
        if present.get(holder) == Some(&Run::Paused) {
            return true;
        }
        next.extend(holders.get(holder).into_iter().flatten());
    }
    false
}

fn delay<'a>(
    waiter: &'a Command,
    holders: &HashMap<&'a Command, Vec<&'a Command>>,
    remaining: &impl Fn(&Command) -> Option<Duration>,
    visiting: &mut HashSet<&'a Command>,
) -> Option<Duration> {
    if !visiting.insert(waiter) {
        return None;
    }
    let mut longest = Duration::ZERO;
    for holder in holders.get(waiter).into_iter().flatten() {
        let after = match holders.contains_key(holder) {
            true => delay(holder, holders, remaining, visiting)?,
            false => Duration::ZERO,
        };
        longest = longest.max(remaining(holder)?.saturating_add(after));
    }
    visiting.remove(waiter);
    Some(longest)
}

/// The groups of commands that `waits` has waiting for each other, each
/// group once, in the order its first member waits.
pub(super) fn cycles(waits: &[Wait]) -> Vec<Vec<Command>> {
    let holders = holders(waits);
    let reaches = |from: &Command| {
        let mut seen: HashSet<&Command> = HashSet::new();
        let mut next: Vec<&Command> = holders.get(from).cloned().unwrap_or_default();
        while let Some(command) = next.pop() {
            if seen.insert(command) {
                next.extend(holders.get(command).into_iter().flatten());
            }
        }
        seen
    };
    let reach: HashMap<&Command, HashSet<&Command>> = holders
        .keys()
        .map(|waiter| (*waiter, reaches(waiter)))
        .collect();
    let mut grouped: HashSet<&Command> = HashSet::new();
    let mut cycles = Vec::new();
    for wait in waits {
        let first = &wait.waiter;
        if grouped.contains(first) || !reach[first].contains(first) {
            continue;
        }
        let mut cycle: Vec<Command> = (reach[first].iter())
            .filter(|other| reach.get(*other).is_some_and(|back| back.contains(first)))
            .map(|other| (*other).clone())
            .collect();
        cycle.sort();
        grouped.extend(
            reach[first]
                .iter()
                .copied()
                .filter(|other| cycle.contains(*other)),
        );
        cycles.push(cycle);
    }
    cycles
}
