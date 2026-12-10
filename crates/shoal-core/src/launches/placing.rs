use anyhow::{Result, ensure};
use shoal_protocol::launches::{
    Launch, StartTarget,
    placing::{Attach, Placing, Terminal},
};

use crate::{
    agent::Agent,
    config::{Effective, modes::ModeName},
    terminal::Placement,
};

#[derive(Debug, Clone, Copy)]
pub struct Start<'a> {
    pub launch: &'a Launch,
    pub mode: &'a ModeName,
    pub agent: Option<&'a Agent>,
    pub issue_linked: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Calling<'a> {
    pub terminal: &'a Terminal,
    pub starts_in_its_terminal: bool,
    pub background_refused: Option<&'a str>,
}

pub fn leaves(terminal: &Terminal, starts_in_its_terminal: bool) -> bool {
    !terminal.here && !(starts_in_its_terminal && terminal.attended)
}

pub fn placing(settings: &Effective, calling: Calling, start: Start) -> Result<Placing> {
    let Calling {
        terminal,
        starts_in_its_terminal,
        ..
    } = calling;
    let runs_own_way = |agent: &Agent| {
        crate::agents::agent_integration(settings, agent)
            .launch()
            .is_detached()
    };
    let caller = Caller {
        terminal,
        own_way: starts_in_its_terminal && start.agent.is_some_and(runs_own_way),
        user: starts_in_its_terminal && terminal.attended,
        leaves: leaves(terminal, starts_in_its_terminal),
    };
    if runs_elsewhere(start.launch) && shown_elsewhere(settings, &caller, start) {
        return Ok(Placing {
            elsewhere: true,
            now: true,
            ..Placing::default()
        });
    }
    let attach = attach(settings, &caller, start);
    let mut placing = Placing {
        attach,
        ..Placing::default()
    };
    if caller.leaves {
        ensure!(
            start.agent.is_none() || !terminal.focus,
            "a call without a terminal starts its agent detached, with nothing to focus; leave out --focus, or pass --here to run it in place"
        );
        placing.unplaceable = (calling.background_refused)
            .filter(|_| attach.is_none())
            .map(str::to_owned);
    }
    if attach.is_some() {
        placing.here = true;
        placing.needs_this_machine = terminal.here || !terminal.attended || caller.own_way;
        placing.now =
            starts_in_its_terminal && waited_for(settings, terminal.attended, terminal, start);
    }
    Ok(placing)
}

struct Caller<'a> {
    terminal: &'a Terminal,
    own_way: bool,
    user: bool,
    leaves: bool,
}

fn attach(settings: &Effective, caller: &Caller, start: Start) -> Option<Attach> {
    if runs_elsewhere(start.launch) {
        return None;
    }
    if caller.leaves {
        return caller.own_way.then_some(Attach::Here);
    }
    // Without a host that opens places beside it, a terminal runs every
    // start's agent here.
    if caller.terminal.here || !opens_beside(settings, caller.terminal) {
        return Some(Attach::Here);
    }
    let requested = caller.terminal.focus.then_some(Placement::Focus);
    let waits_for_user = start.agent.is_none() || waits(start);
    let placement = Placement::of(settings, start.mode, requested, waits_for_user);
    // The queue starts only an agent of its own in the background; a
    // shell, or an agent that runs its own way, takes a place from here.
    let queued = start.agent.is_some() && !caller.own_way;
    match (placement, queued) {
        (Placement::Focus, _) => Some(Attach::Beside { focused: true }),
        (Placement::Background, false) => Some(Attach::Beside { focused: false }),
        (Placement::Background, true) => None,
    }
}

fn opens_beside(settings: &Effective, terminal: &Terminal) -> bool {
    if terminal.in_place || !terminal.attended {
        return false;
    }
    let host = crate::terminal::hosts::current_for(settings, &terminal.hosts, terminal.shows);
    host.places().is_some()
}

fn runs_elsewhere(launch: &Launch) -> bool {
    launch.machine.is_some() || launch.forwarded.is_some()
}

fn shown_elsewhere(settings: &Effective, caller: &Caller, start: Start) -> bool {
    let attended = caller.user && !caller.own_way;
    caller.terminal.here || waited_for(settings, attended, caller.terminal, start)
}

fn waited_for(settings: &Effective, attended: bool, terminal: &Terminal, start: Start) -> bool {
    let requested = terminal.focus.then_some(Placement::Focus);
    let placement = Placement::of(settings, start.mode, requested, waits(start));
    placement == Placement::Focus
        && (terminal.focus || (attended && start.launch.blockers.is_empty()))
}

fn waits(start: Start) -> bool {
    let launch = start.launch;
    let on_issue = start.issue_linked
        || launch.issue.is_some()
        || matches!(
            launch.target,
            Some(StartTarget::Issue(_) | StartTarget::Number(_))
        );
    !on_issue && launch.task.is_empty() && launch.prompt.is_none()
}

#[cfg(test)]
mod tests;
