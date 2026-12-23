use anyhow::{Context, Result, ensure};
use shoal_protocol::assignments::Done;
use shoal_refs::CommitId;
use shoal_selectors::Selector;

use super::done_notice;
use crate::{
    follow_ups::{FollowUp, FollowUps, Notice},
    item_numbers::ItemNumber,
    model::{Completion, HandedBack, Space},
    notifications::AlertKind,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct Request {
    pub keep_demos: bool,
    pub runs_hook: bool,
}

#[derive(Debug, Default)]
pub(super) struct Recorded {
    pub replaced: bool,
    pub progressed: bool,
    pub closed: Vec<ItemNumber>,
    pub follow_ups: FollowUps,
}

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

/// What a mark that changed something, or reruns the hook, records with
/// its completion besides the follow-ups after the commit: the notice to
/// the coordinator and the end of what the space's agents left.
#[derive(Debug, PartialEq)]
pub(super) struct Marked {
    pub notice: Notice,
    pub follow_ups: FollowUps,
}

/// Refuses a repeat that changed nothing, unless it reruns the hook, the one
/// effect a repeated `done` may have left. Finished work needs no agent, so the
/// space's agent has nothing to restore, and only naming the space in `shoal
/// restore` restores it now.
pub(super) fn done(
    space: &Space,
    completion: &Completion,
    recorded: Recorded,
    request: Request,
) -> Result<Marked> {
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
    let follow_ups = (demos.and(recorded.follow_ups)).then(FollowUp::EndHandedRuns(id.clone()));
    Ok(Marked { notice, follow_ups })
}

pub(super) fn undone(
    taken: Option<(Completion, FollowUps)>,
    reopened: FollowUps,
) -> Result<(Completion, FollowUps)> {
    let (completion, withdrawn) = taken.context("the space is not marked done")?;
    let follow_ups = reopened.and(withdrawn);
    Ok((completion, follow_ups))
}

#[cfg(test)]
mod tests;
