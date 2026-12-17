//! The decisions of `shoal done` and its withdrawal: pure functions over
//! what their transactions read and changed, which return what follows.
use anyhow::{Context, Result, ensure};
use shoal_protocol::{agent_ends::EndCause, assignments::Done, threads::CloseCause};
use shoal_refs::CommitId;
use shoal_selectors::Selector;

use super::done_notice;
use crate::{
    follow_ups::{FollowUp, FollowUps, Notice},
    item_numbers::ItemNumber,
    model::{Completion, HandedBack, Space},
    notifications::AlertKind,
    opened_elsewhere::Followed,
};

/// What `shoal done` asks for besides the completion it records.
#[derive(Debug, Clone, Copy)]
pub(super) struct Request {
    pub keep_demos: bool,
    /// Whether the space's post-done hook runs once it is recorded.
    pub runs_hook: bool,
}

/// What recording a completion changed in its transaction.
#[derive(Debug, Default)]
pub(super) struct Recorded {
    /// It differs from the completion recorded before.
    pub replaced: bool,
    /// It changed the status line or removed a blocker.
    pub progressed: bool,
    pub closed: Vec<ItemNumber>,
    /// What its writers returned.
    pub follow_ups: FollowUps,
}

/// With cleanup also when the space's settings request it.
pub(super) fn completion(
    done: Done,
    head: CommitId,
    results: Vec<HandedBack>,
    cleanup_by_default: bool,
) -> Completion {
    Completion {
        head,
        cleanup: done.cleanup || cleanup_by_default,
        integrated: done.integrated,
        results,
        summary: done.summary,
        error: None,
    }
}

/// What `shoal done --integrated` records over the completion recorded
/// before, keeping what that says otherwise.
pub(super) fn integrated(recorded: Option<Completion>, head: CommitId) -> Completion {
    match recorded {
        Some(recorded) => Completion {
            head,
            integrated: true,
            ..recorded
        },
        None => Completion {
            head,
            cleanup: false,
            integrated: true,
            results: Vec::new(),
            summary: None,
            error: None,
        },
    }
}

/// Refuses a repeat that changed nothing, unless it reruns the hook, the
/// one effect a repeated `done` may have left. Otherwise stops the demos
/// and the space's `shoal run` commands that runners hold, tells other
/// machines and the coordinator, and leaves the space's agent
/// nothing to restore: finished work needs no agent, and only naming the
/// space in `shoal restore` restores it now.
pub(super) fn done(
    space: &Space,
    completion: &Completion,
    recorded: Recorded,
    request: Request,
) -> Result<FollowUps> {
    let changed = recorded.replaced || recorded.progressed || !recorded.closed.is_empty();
    ensure!(
        changed || request.runs_hook,
        "the space is already marked done at this HEAD"
    );
    let id = &space.id;
    let demos = match request.keep_demos {
        true => FollowUps::default(),
        false => FollowUps::call(FollowUp::StopDemos(id.clone())),
    };
    let notice = Notice {
        name: space.name.clone(),
        id: id.clone(),
        kind: AlertKind::SpaceDone,
        message: done_notice(
            &Selector::from(space.number).to_string(),
            completion,
            &recorded.closed,
        ),
    };
    Ok((demos.and(recorded.follow_ups))
        .then(FollowUp::TellOtherMachines(
            id.clone(),
            Followed::Closed(CloseCause::Completion),
        ))
        .then(FollowUp::EndHandedRuns(id.clone()))
        .then(FollowUp::ForgetLastSessions(id.clone()))
        .then(FollowUp::CancelStoppedRestores(
            id.clone(),
            EndCause::WorkDone,
        ))
        .then(FollowUp::Notify(notice)))
}

/// Refuses a space that is not marked done. Otherwise tells other machines
/// that the threads its completion closed reopen.
pub(super) fn undone(
    space: &Space,
    taken: Option<(Completion, FollowUps)>,
    reopened: FollowUps,
) -> Result<(Completion, FollowUps)> {
    let (completion, withdrawn) = taken.context("the space is not marked done")?;
    let follow_ups = reopened
        .then(FollowUp::TellOtherMachines(
            space.id.clone(),
            Followed::Reopened(CloseCause::Completion),
        ))
        .and(withdrawn);
    Ok((completion, follow_ups))
}

#[cfg(test)]
mod tests;
