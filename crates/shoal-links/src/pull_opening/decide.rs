use anyhow::{Result, bail};
use shoal_protocol::links::OpenOutcome;
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent, PullOpeningStep};
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome};

use super::record::{PullOpeningRecord, PullOpeningState};

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Worker(&'a PullOpeningEvent),
    Cancel,
    Restarted,
    /// `opened` is what the daemon answered that worker's request to open
    /// the PR, which the worker may never have reported.
    Lost {
        opened: Option<&'a OpenOutcome>,
    },
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    pub record: Option<PullOpeningRecord>,
    pub interrupt: bool,
}

#[derive(Debug, Clone)]
pub enum Next {
    Stay,
    Move(PullOpeningState),
    End(Ending),
}

#[derive(Debug, Clone)]
pub enum Ending {
    Opened(OpenOutcome),
    Failed(Failure),
    Cancelled,
}

impl Decision {
    fn stay() -> Self {
        Self::to(Next::Stay)
    }

    fn to(next: Next) -> Self {
        Self {
            next,
            record: None,
            interrupt: false,
        }
    }

    fn end(ending: Ending) -> Self {
        Self::to(Next::End(ending))
    }

    fn with(self, record: PullOpeningRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

pub const FIRST: PullOpeningState = PullOpeningState::Pushing;

pub fn decide(
    state: PullOpeningState,
    record: &PullOpeningRecord,
    event: &Event<'_>,
) -> Result<Decision> {
    match event {
        Event::Restarted => {
            let restarted = PullOpeningRecord {
                resumed: true,
                worker: None,
                ..record.clone()
            };
            Ok(recover(state, restarted, None))
        }
        Event::Lost { opened } => Ok(recover(state, record.clone(), *opened)),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Worker(event) => reported(state, record, event),
    }
}

/// The push step asks the daemon again whether the PR may open and whether
/// the push is held, a push of what the remote has changes nothing, and the
/// opening finds the PR a cut-off opening made. A cancel that the cut-off
/// worker never answered ends the opening, and so does the answer `opened`
/// that it never reported.
fn recover(
    state: PullOpeningState,
    record: PullOpeningRecord,
    opened: Option<&OpenOutcome>,
) -> Decision {
    if ends_cancelled(state, &record) {
        return Decision::end(Ending::Cancelled).with(record);
    }
    match (state, opened) {
        (PullOpeningState::Opening, Some(outcome)) => {
            Decision::end(Ending::Opened(outcome.clone())).with(record)
        }
        _ => Decision::stay().with(record),
    }
}

fn cancelled(state: PullOpeningState, record: &PullOpeningRecord) -> Decision {
    match state {
        PullOpeningState::Pushing => Decision {
            interrupt: true,
            ..Decision::stay().with(PullOpeningRecord {
                cancelled: true,
                ..record.clone()
            })
        },
        PullOpeningState::Opening => Decision::stay(),
    }
}

fn ends_cancelled(state: PullOpeningState, record: &PullOpeningRecord) -> bool {
    state == PullOpeningState::Pushing && record.cancelled
}

fn reported(
    state: PullOpeningState,
    record: &PullOpeningRecord,
    event: &PullOpeningEvent,
) -> Result<Decision> {
    if ends_cancelled(state, record) {
        return Ok(Decision::end(Ending::Cancelled));
    }
    use PullOpeningState::{Opening, Pushing};
    Ok(match (state, event) {
        (_, PullOpeningEvent::Begun) => Decision::stay(),
        (_, PullOpeningEvent::Failed { step, failure }) if *step == step_of(state) => {
            Decision::end(Ending::Failed(failure.clone()))
        }
        (Pushing, PullOpeningEvent::Pushed { held }) => {
            Decision::to(Next::Move(Opening)).with(PullOpeningRecord {
                push_held: *held,
                ..record.clone()
            })
        }
        (Opening, PullOpeningEvent::Opened { outcome }) => {
            Decision::end(Ending::Opened(outcome.clone()))
        }
        (state, _) => bail!(
            "the PR opening waits to {}, not for the result of another step",
            step_of(state)
        ),
    })
}

pub fn step_of(state: PullOpeningState) -> PullOpeningStep {
    match state {
        PullOpeningState::Pushing => PullOpeningStep::Push,
        PullOpeningState::Opening => PullOpeningStep::Open,
    }
}

pub fn action(state: PullOpeningState, record: &PullOpeningRecord) -> PullOpeningAction {
    let workspace = record.workspace.clone();
    match state {
        PullOpeningState::Pushing => PullOpeningAction::Push {
            workspace,
            labels: record.options.labels.clone(),
        },
        PullOpeningState::Opening => PullOpeningAction::Open {
            workspace,
            options: record.options.clone(),
            held: record.push_held,
        },
    }
}

pub fn end(ending: Ending) -> Ended {
    match ending {
        Ending::Opened(outcome) => Ended::Succeeded(Box::new(Outcome::Opened(outcome))),
        Ending::Failed(failure) => Ended::Failed(failure),
        Ending::Cancelled => Ended::Failed(Failure::Failed {
            message: "the PR opening was cancelled before its PR started to open; a branch it pushed stays on its remote, and shoal pr open opens the PR".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests;
