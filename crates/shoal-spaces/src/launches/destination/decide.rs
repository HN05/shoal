//! The decision of the machine a start goes to, over the facts read for it.
//! `docs/design/hub.md` (Placement) states the rules.
use anyhow::{Result, bail};

use crate::refusal::{Reason, Refusal};
use shoal_protocol::hub::Member;

/// A machine of the hub that a fact of a start points to.
#[derive(Debug, Clone)]
pub(crate) enum Machine {
    /// The caller's.
    Here,
    Elsewhere(Box<Member>),
    /// Whichever machine claims a space that waits in the hub's pool.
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

/// A space a start goes into, reopens or waits for, and where it runs.
#[derive(Debug, Clone)]
pub(crate) struct Located {
    /// The space as the start names it, else its number.
    pub space: String,
    pub machine: Machine,
    /// Whether the caller's scope reaches it. Only such a space counts, so
    /// neither the start nor its refusal tells where any other runs.
    pub reached: bool,
}

/// What the start's machine is decided from, a field for each rule.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// The machine `--machine` names.
    pub named: Option<Machine>,
    /// What needs the caller's machine, such as `--here`.
    pub needs_here: Option<&'static str>,
    /// The workspace `--in` names.
    pub in_workspace: Option<Located>,
    /// The workspace the start would reopen, by its branch or issue.
    pub reopened: Option<Located>,
    /// The workspace `--copy` names, whose machine makes the copy unless
    /// `--machine` or what needs the caller's machine sends the start
    /// elsewhere, which the copy's files go to.
    pub copied: Option<Located>,
    /// The workspaces whose worktrees the start's space reads.
    pub reads: Vec<Located>,
}

/// Where a start goes.
#[derive(Debug)]
pub(crate) enum Destination {
    /// The machine a fact fixes.
    Fixed(Machine),
    /// The machine the hub's placement policy chooses.
    Placed,
}

/// The machine the first fact that applies points to, by the rules in
/// their order, else placement. Refused where two facts point to different
/// machines, or where the one they fix is not connected.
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

/// Each fact that points to a machine, in the order of the rules, with
/// what it says.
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
    for read in facts.reads.iter().filter(reached) {
        let said = format!("the workspace {} that --read names", read.space);
        pointing.push(located(read, said));
    }
    pointing
}

/// Names what each fact says, and what brings them to one machine.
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
