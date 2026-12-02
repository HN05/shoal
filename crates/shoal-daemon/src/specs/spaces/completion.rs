//! `done` and `undoDone`, which `shoal done` and `shoal done --undo` decide
//! in `shoal_spaces::spaces::done::decide`.
//!
//! What a completion's writers report, such as whether it replaced the
//! recorded one or closed threads, comes from the spec's state before the
//! step. What they change, and what the agents subsystem does for the
//! follow-ups, is stated here in the spec's terms, until those decisions
//! are pure functions too.
use std::path::Path;

use anyhow::{Context, Result};
use shoal_protocol::{
    assignments::Done,
    item_numbers::ItemNumber,
    model::{Completion, Space},
    test_support,
};
use shoal_spaces::{
    follow_ups::{FollowUp, FollowUps},
    spaces::done::decide::{Recorded, Request},
};

use super::{Agent, Carrier, Decisions, Picks, SleepReason, State, StopCause, Work};

/// `shoal done` without demos to keep or a hook to run, which the spec
/// leaves out.
const REQUEST: Request = Request {
    keep_demos: false,
    runs_hook: false,
};

pub fn done(decisions: Decisions, state: &State, picks: &Picks) -> Result<State> {
    let name = picks.s.get()?;
    let completion =
        (decisions.completion)(requested(*picks.flag.get()?), head(), Vec::new(), false);
    let recorded = recorded(state, name, &completion)?;
    let follow_ups = (decisions.done)(&space(name), &completion, recorded, REQUEST)?;
    let mut next = completed(state, name, completion.cleanup)?;
    next.agent
        .insert(name.clone(), agent_after(state, name, &follow_ups)?);
    Ok(next)
}

pub fn undo_done(decisions: Decisions, state: &State, picks: &Picks) -> Result<State> {
    let name = picks.s.get()?;
    let taken = match *read(&state.work, name)? {
        Work::Open => None,
        Work::Done(cleanup) => {
            let completion = (decisions.completion)(requested(cleanup), head(), Vec::new(), false);
            Some((completion, FollowUps::default()))
        }
    };
    // Withdrawing a completion moves no agent, so its follow-ups map to
    // nothing in the spec.
    let _withdrawn = (decisions.undone)(&space(name), taken, FollowUps::default())?;
    withdrawn(state, name)
}

fn requested(cleanup: bool) -> Done {
    Done {
        cleanup,
        ..Done::default()
    }
}

/// What recording `completion` reports: whether it replaced the recorded
/// one, removed blockers and closed threads that waited.
fn recorded(state: &State, name: &str, completion: &Completion) -> Result<Recorded> {
    let threads = *read(&state.waiting_thread, name)?;
    Ok(Recorded {
        replaced: *read(&state.work, name)? != Work::Done(completion.cleanup),
        progressed: *read(&state.blocked, name)?,
        closed: if threads { vec![thread()] } else { Vec::new() },
        follow_ups: FollowUps::default(),
    })
}

/// What recording a completion changes: the work is done, its blockers go
/// and the threads that waited close.
fn completed(state: &State, name: &str, cleanup: bool) -> Result<State> {
    let mut next = state.clone();
    next.work.insert(name.to_owned(), Work::Done(cleanup));
    next.blocked.insert(name.to_owned(), false);
    next.waiting_thread.insert(name.to_owned(), false);
    let closed = *read(&state.closed_by_done, name)? || *read(&state.waiting_thread, name)?;
    next.closed_by_done.insert(name.to_owned(), closed);
    Ok(next)
}

/// What withdrawing a completion changes: the work opens again, and the
/// threads its completion closed reopen.
fn withdrawn(state: &State, name: &str) -> Result<State> {
    let mut next = state.clone();
    next.work.insert(name.to_owned(), Work::Open);
    let reopened = *read(&state.waiting_thread, name)? || *read(&state.closed_by_done, name)?;
    next.waiting_thread.insert(name.to_owned(), reopened);
    next.closed_by_done.insert(name.to_owned(), false);
    Ok(next)
}

/// The space's agent once the agents subsystem has run `follow_ups`.
fn agent_after(state: &State, name: &str, follow_ups: &FollowUps) -> Result<Agent> {
    let wrapper = *read(&state.wrapper_waits, name)?;
    let agent = *read(&state.agent, name)?;
    Ok((follow_ups.calls().iter()).fold(agent, |agent, call| followed(agent, wrapper, call)))
}

/// What the agents subsystem does to `agent` for `call`: forgetting the
/// last sessions drops a manual stop's session and the restore of one, and
/// cancelling the stopped restores stops the restores the daemon would
/// carry out, with a restart under way.
fn followed(agent: Agent, wrapper: bool, call: &FollowUp) -> Agent {
    match (call, agent) {
        (FollowUp::ForgetLastSessions(_), Agent::Stopped(cause)) if cause.leaves_last_session() => {
            Agent::None
        }
        (
            FollowUp::ForgetLastSessions(_),
            Agent::RestoreQueued(Carrier::LastSession)
            | Agent::RestoreStarting(Carrier::LastSession),
        ) => Agent::None,
        (
            FollowUp::CancelStoppedRestores(_),
            Agent::RestoreQueued(Carrier::ByDaemon)
            | Agent::RestoreStarting(Carrier::ByDaemon)
            | Agent::Restarting,
        ) => Agent::Stopped(StopCause::WorkDone),
        (FollowUp::CancelStoppedRestores(_), Agent::Asleep(reason))
            if reason.carrier(wrapper) == Carrier::ByDaemon =>
        {
            Agent::Stopped(StopCause::WorkDone)
        }
        _ => agent,
    }
}

impl StopCause {
    /// A manual stop leaves a last session rather than a recovery record.
    fn leaves_last_session(self) -> bool {
        matches!(self, Self::UserStop | Self::OwnExit | Self::CrashSignal)
    }
}

impl SleepReason {
    /// A between-turn stop's restore stays with its waiting wrapper; the
    /// daemon carries out any other.
    fn carrier(self, wrapper: bool) -> Carrier {
        match (self, wrapper) {
            (Self::SleptIdle | Self::MakingRoom | Self::TurnRetry, true) => Carrier::ByWrapper,
            _ => Carrier::ByDaemon,
        }
    }
}

fn read<'a, T>(region: &'a std::collections::BTreeMap<String, T>, name: &str) -> Result<&'a T> {
    region
        .get(name)
        .with_context(|| format!("the state has no space {name}"))
}

fn space(name: &str) -> Space {
    test_support::chat(name, None, "chat", Path::new("/root"))
}

fn head() -> shoal_refs::CommitId {
    "abc".to_owned().into()
}

fn thread() -> ItemNumber {
    "1.1".parse().expect("a thread's number")
}
