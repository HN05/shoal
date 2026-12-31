//! `docs/design/hub.md` (Placement) states the rules.
use anyhow::{Result, bail};

use crate::refusal::{Reason, Refusal};
use shoal_protocol::hub::Member;

#[derive(Debug, Clone)]
pub(crate) enum Machine {
    Here,
    Elsewhere(Box<Member>),
    Pool,
}

impl Machine {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Here, Self::Here) | (Self::Pool, Self::Pool) => true,
            (Self::Elsewhere(one), Self::Elsewhere(other)) => one.id == other.id,
            _ => false,
        }
    }

    fn described(&self) -> String {
        match self {
            Self::Here => "this machine".to_owned(),
            Self::Elsewhere(machine) => format!("machine {}", machine.name),
            Self::Pool => "the machine that claims it from the hub's pool".to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Located {
    pub space: String,
    pub machine: Machine,
    /// Only a space the caller's scope reaches counts, so neither the start nor
    /// its refusal tells where any other runs.
    pub reached: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub named: Option<Machine>,
    pub needs_here: Option<&'static str>,
    pub in_workspace: Option<Located>,
    pub reopened: Option<Located>,
    /// The copied workspace's machine makes the copy unless `--machine` or what
    /// needs the caller's machine sends the start elsewhere, which the copy's
    /// files go to.
    pub copied: Option<Located>,
    /// The worktree `--write` names, which a start that something else sends
    /// elsewhere works in a replica of.
    pub written: Option<LocatedWorktree>,
    /// What `--read` names on a machine that is not connected, where the
    /// start can only go once it is back, or this machine, whose replica
    /// stands in for a worktree's home. What `--read` names on connected
    /// machines leaves the machine to placement.
    pub offline_reads: Vec<Located>,
    pub offline_read_worktrees: Vec<LocatedWorktree>,
}

#[derive(Debug, Clone)]
pub(crate) struct LocatedWorktree {
    pub worktree: String,
    pub machine: Machine,
}

#[derive(Debug)]
pub(crate) enum Destination {
    Fixed(Machine),
    Placed,
}

/// Whether none of `facts` fixes the machine.
pub(crate) fn open(facts: &Facts) -> bool {
    pointing(facts).is_empty()
}

pub(crate) fn destination(facts: &Facts) -> Result<Destination> {
    let pointing = pointing(facts);
    let Some((_, first)) = pointing.first() else {
        return Ok(Destination::Placed);
    };
    if pointing.iter().any(|(_, machine)| !machine.same(first)) {
        bail!(conflict(&pointing));
    }
    if let Machine::Elsewhere(machine) = first
        && !machine.connected
    {
        let why = &pointing[0].0;
        let message = format!(
            "{why}, which is not connected; run this once it is back, or bring the spaces to a connected machine with shoal move <space> --machine <name>"
        );
        // The start never reached it, so a caller whose placement chose it
        // places the start again.
        return Err(Refusal::new(Reason::DroppedOut, message).into());
    }
    Ok(Destination::Fixed(first.clone()))
}

fn pointing(facts: &Facts) -> Vec<(String, Machine)> {
    let mut pointing = Vec::new();
    if let Some(machine) = &facts.named {
        pointing.push((
            format!("--machine names {}", machine.described()),
            machine.clone(),
        ));
    }
    if let Some(needs) = facts.needs_here {
        pointing.push((format!("{needs} needs this machine"), Machine::Here));
    }
    let located = |located: &Located, said: String| {
        let machine = &located.machine;
        (
            format!("{said} runs on {}", machine.described()),
            machine.clone(),
        )
    };
    let reached = |located: &&Located| located.reached;
    if let Some(workspace) = facts.in_workspace.as_ref().filter(reached) {
        let said = format!("the workspace {} that --in names", workspace.space);
        pointing.push(located(workspace, said));
    }
    if let Some(workspace) = facts.reopened.as_ref().filter(reached) {
        let said = format!("the workspace {} it reopens", workspace.space);
        pointing.push(located(workspace, said));
    }
    let carries_copy = facts.named.is_some() || facts.needs_here.is_some();
    if let Some(source) = facts.copied.as_ref().filter(reached)
        && !carries_copy
    {
        let said = format!("the workspace {} it copies", source.space);
        pointing.push(located(source, said));
    }
    let placed = |located: &LocatedWorktree, flag: &str| {
        let machine = &located.machine;
        let said = format!(
            "the worktree {} that {flag} names is on {}",
            located.worktree,
            machine.described()
        );
        (said, machine.clone())
    };
    if pointing.is_empty()
        && let Some(written) = &facts.written
    {
        pointing.push(placed(written, "--write"));
    }
    if pointing.is_empty() {
        let worktrees = facts.offline_read_worktrees.iter();
        pointing.extend(worktrees.map(|read| placed(read, "--read")));
        for read in facts.offline_reads.iter().filter(reached) {
            let said = format!("the workspace {} that --read names", read.space);
            pointing.push(located(read, said));
        }
    }
    pointing
}

fn conflict(pointing: &[(String, Machine)]) -> String {
    let said = (pointing.iter())
        .map(|(said, _)| said.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "the start cannot go to one machine: {said}. Start it on one of them with --machine <name>, or bring its spaces to one machine with shoal move <space> --machine <name>"
    )
}

#[cfg(test)]
mod tests;
