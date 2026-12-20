use anyhow::{Result, bail, ensure};
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::links::approved_push::{ApprovedPushAction, ApprovedPushEvent};
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome};

use super::record::{ApprovedPushRecord, ApprovedPushState};

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Worker(&'a ApprovedPushEvent),
    Cancel,
    Restarted,
    Lost,
    /// What deciding the request came to, once the remote had the push.
    Decided(Result<&'a Decided, &'a Failure>),
}

/// The decided request, and what tells its workspace of the decision.
#[derive(Debug, Clone)]
pub struct Decided {
    pub request: ApprovalRequest,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    pub record: Option<ApprovedPushRecord>,
    pub interrupt: bool,
}

#[derive(Debug, Clone)]
pub enum Next {
    Stay,
    Move(ApprovedPushState),
    End(Ending),
}

/// A decided request is concluded with the operation's end, and the
/// request of any other end waits for its decider again.
#[derive(Debug, Clone)]
pub enum Ending {
    Decided(Box<Decided>),
    Failed(Failure),
    Cancelled,
}

/// What follows a recorded state: the worker's next step, or the daemon's
/// decision of the request.
#[derive(Debug, Clone)]
pub enum Step {
    Worker(ApprovedPushAction),
    Decide,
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

    fn with(self, record: ApprovedPushRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

pub const FIRST: ApprovedPushState = ApprovedPushState::Pushing;

/// A replacement worker's first report gets the step of the recorded
/// state, which is safe to repeat.
pub fn decide(
    state: ApprovedPushState,
    record: &ApprovedPushRecord,
    event: &Event<'_>,
) -> Result<Decision> {
    match event {
        Event::Restarted => Ok(Decision::stay().with(ApprovedPushRecord {
            worker: None,
            ..record.clone()
        })),
        Event::Lost => Ok(Decision::stay()),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Worker(event) => reported(state, record, event),
        Event::Decided(decided) => concluded(state, *decided),
    }
}

fn cancelled(state: ApprovedPushState, record: &ApprovedPushRecord) -> Decision {
    match state {
        ApprovedPushState::Pushing => Decision {
            interrupt: true,
            ..Decision::stay().with(ApprovedPushRecord {
                cancelled: true,
                ..record.clone()
            })
        },
        ApprovedPushState::Deciding => Decision::stay(),
    }
}

/// A push the remote accepted before a cancel reached the worker goes on
/// to decide its request, and a cancel ends a push the remote lacks.
/// A check that fails after a cancel leaves the remote unknown.
fn reported(
    state: ApprovedPushState,
    record: &ApprovedPushRecord,
    event: &ApprovedPushEvent,
) -> Result<Decision> {
    use ApprovedPushEvent::{Begun, Failed, Pushed, Unpushed};
    use ApprovedPushState::{Deciding, Pushing};
    Ok(match (state, event) {
        (Pushing, Pushed) => Decision::to(Next::Move(Deciding)),
        (_, Begun) => Decision::stay(),
        (Pushing, Unpushed) if record.cancelled => Decision::end(Ending::Cancelled),
        (Pushing, Failed { failure }) if record.cancelled => {
            Decision::end(Ending::Failed(unchecked(record, failure)))
        }
        (Pushing, Failed { failure }) => Decision::end(Ending::Failed(failure.clone())),
        (Pushing, Unpushed) => bail!("the approved push was not cancelled, so nothing checks it"),
        (Deciding, _) => bail!("the approved push is deciding its request, and takes no push"),
    })
}

fn unchecked(record: &ApprovedPushRecord, failure: &Failure) -> Failure {
    let push = &record.push;
    let reason = (failure.message()).map_or_else(|| failure.code().to_string(), Into::into);
    Failure::Failed {
        message: format!(
            "the approved push was cancelled, and Shoal could not check whether {} has {}: \
             {reason}; check the remote before denying its approval request",
            push.remote,
            push.short_destination()
        ),
    }
}

fn concluded(state: ApprovedPushState, decided: Result<&Decided, &Failure>) -> Result<Decision> {
    ensure!(
        state == ApprovedPushState::Deciding,
        "the approved push decides its request only once the remote has it"
    );
    Ok(Decision::end(match decided {
        Ok(decided) => Ending::Decided(Box::new(decided.clone())),
        Err(failure) => Ending::Failed(failure.clone()),
    }))
}

pub fn step(state: ApprovedPushState, record: &ApprovedPushRecord) -> Step {
    match state {
        ApprovedPushState::Pushing => {
            let (workspace, push) = (record.workspace.clone(), record.push.clone());
            Step::Worker(match record.cancelled {
                true => ApprovedPushAction::Check { workspace, push },
                false => ApprovedPushAction::Push { workspace, push },
            })
        }
        ApprovedPushState::Deciding => Step::Decide,
    }
}

pub fn end(ending: Ending) -> Ended {
    match ending {
        Ending::Decided(decided) => {
            Ended::Succeeded(Box::new(Outcome::Decided(Box::new(decided.request))))
        }
        Ending::Failed(failure) => Ended::Failed(failure),
        Ending::Cancelled => Ended::Failed(Failure::Failed {
            message: CANCELLED.to_owned(),
        }),
    }
}

const CANCELLED: &str = "the approved push was cancelled before its remote accepted it; its approval request waits for a decision again";

#[cfg(test)]
mod tests;
