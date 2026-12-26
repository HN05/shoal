//! The decisions of a restart: pure functions of where it stands, its
//! record and an event, which return its next state, its record's change,
//! the answer its requests receive and what follows the commit.
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;

use super::answers::{Answer, Waiter};
use super::failures::Reason;
use super::record::{Recorded, RestartRecord};
use super::steps::RestartState;
use crate::agent::Agent;
use crate::follow_ups::FollowUps;
use shoal_terminal::sessions::Origin;

/// What happens to a restart: a step's result, or a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The daemon begins it, and stops the agent for it next.
    Begin,
    /// A newer restart of the same agent, which a begun one takes, for this
    /// waiter.
    Join(&'a Recorded, Waiter),
    /// The stop this attempt of it began did not reach the agent: the
    /// agent's wrapper reconnected still running it. A later attempt stays.
    Undelivered(u32),
    /// The stopped agent's processes are not proven ended, for this reason.
    Waits(&'a str),
    /// The agent's wrapper takes how the restart starts the agent again.
    Settle,
    /// The agent's wrapper finishes, and a new wrapper starts this agent,
    /// which ran as these executions before the one it runs as now.
    HandOver(&'a Agent, &'a [ExecutionId]),
    /// This agent queue entry starts the new wrapper.
    Starts(&'a QueueEntryId),
    /// The agent's wrapper resumes it with the restart's options.
    Resume,
    /// The agent's wrapper reattached still waiting to restore the agent:
    /// the resume never reached it.
    Unresumed,
    /// The new wrapper registered the agent as this execution, applying
    /// the restart's options.
    Registered(&'a ExecutionId),
    /// The agent's wrapper started it, in this place when it runs in a
    /// terminal host.
    Started(Option<&'a Origin>),
    /// The agent it is for runs as this execution now, after a restart
    /// that did not take its options.
    Followed(&'a ExecutionId),
    /// The restart under way ends without the agent running again, for
    /// this reason.
    Failed(Reason<'a>),
    /// It ended: it failed for this reason, or else a newer request replaced
    /// it, or it was cancelled.
    Ended(Option<Reason<'a>>),
}

/// What a decision changes, and what follows its commit.
#[must_use]
#[derive(Debug, PartialEq)]
pub struct Decision {
    pub next: Next,
    /// The record, when the decision changed it.
    pub record: Option<RestartRecord>,
    /// What the requests for the restart hear.
    pub answer: Option<Answer>,
    pub follow_ups: FollowUps,
}

/// Where the restart goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(RestartState),
    /// It is over.
    Finish,
}

impl Decision {
    fn stay() -> Self {
        Self::next(Next::Stay)
    }

    fn next(next: Next) -> Self {
        Self {
            next,
            record: None,
            answer: None,
            follow_ups: FollowUps::default(),
        }
    }

    fn with_record(self, record: RestartRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }

    fn answering(self, answer: Answer) -> Self {
        Self {
            answer: Some(answer),
            ..self
        }
    }

    /// The end of a restart, which a newer one waits for when it was under
    /// way.
    fn finish(state: RestartState) -> Self {
        Self {
            follow_ups: FollowUps::wake_if(state.under_way(), Wake::Agents),
            ..Self::next(Next::Finish)
        }
    }
}

/// How `event` changes the restart that stands at `state` and carries
/// `record`. A begun restart goes on until its agent runs again, so only
/// that, a failure or its end finishes it.
pub fn decide(state: RestartState, record: &RestartRecord, event: &Event<'_>) -> Decision {
    use RestartState::{Begun, Renewing, Resumed, Settled, Waiting};
    match (state, event) {
        (Waiting, Event::Begin) => {
            Decision::next(Next::Move(Begun)).with_record(record.begun_again())
        }
        (Begun, Event::Join(request, waiter)) => {
            let joined = Decision::stay().with_record(record.joined(request, *waiter));
            match record.waits() {
                Some(issue) => joined.answering(Answer::Waits(issue.to_owned())),
                None => joined,
            }
        }
        // It waits for the daemon to act on it again, and so do its
        // requests.
        (Begun, Event::Undelivered(attempt)) if *attempt == record.attempt() => Decision {
            follow_ups: FollowUps::wake(Wake::Agents),
            ..Decision::next(Next::Move(Waiting)).answering(Answer::Undelivered)
        },
        // The wrapper runs the agent it resumed.
        (Resumed, Event::Undelivered(attempt)) if *attempt == record.attempt() => {
            Decision::finish(state)
        }
        (Begun | Settled, Event::Waits(issue)) => Decision::stay()
            .with_record(record.waiting_for(issue))
            .answering(Answer::Waits((*issue).to_owned())),
        (Begun, Event::Settle) => Decision::next(Next::Move(Settled)),
        (Settled, Event::HandOver(agent, earlier)) => {
            Decision::next(Next::Move(Renewing)).with_record(record.handed_over(agent, earlier))
        }
        // One start only, though the daemon that takes over may look for it.
        (Renewing, Event::Starts(entry)) if record.start().is_none() => {
            Decision::stay().with_record(record.started_by(entry))
        }
        (Begun | Settled, Event::Resume) => {
            Decision::next(Next::Move(Resumed)).with_record(record.resumed())
        }
        // The wrapper settled how it starts the agent already.
        (Resumed, Event::Unresumed) => Decision::next(Next::Move(Settled)),
        (Renewing, Event::Registered(to)) => {
            Decision::next(Next::Move(Resumed)).with_record(record.following(to).resumed())
        }
        (Resumed, Event::Started(place)) => {
            Decision::finish(state).answering(Answer::Ran(place.cloned()))
        }
        (_, Event::Followed(to)) => Decision::stay().with_record(record.following(to)),
        // A request that still waits is one whose stop never reached the
        // agent.
        (_, Event::Ended(failure)) => {
            let replaced = Reason("a newer request or a cancel replaced the restart");
            let Reason(reason) = failure.unwrap_or(replaced);
            Decision::finish(state).answering(Answer::Failed(reason.to_owned()))
        }
        (Begun | Settled | Renewing | Resumed, Event::Failed(Reason(reason))) => {
            Decision::finish(state).answering(Answer::Failed((*reason).to_owned()))
        }
        (Begun | Settled | Renewing | Resumed, Event::Begin)
        | (Waiting | Settled | Renewing | Resumed, Event::Settle)
        | (Waiting, Event::Failed(_))
        | (Waiting | Settled | Renewing | Resumed, Event::Join(..))
        | (_, Event::Undelivered(_))
        | (Waiting | Renewing | Resumed, Event::Waits(_) | Event::Resume)
        | (Waiting | Begun | Renewing | Resumed, Event::HandOver(..))
        | (Waiting | Begun | Settled | Renewing | Resumed, Event::Starts(_))
        | (Waiting | Begun | Settled | Resumed, Event::Registered(_))
        | (Waiting | Begun | Settled | Renewing, Event::Started(_) | Event::Unresumed) => {
            Decision::stay()
        }
    }
}

#[cfg(test)]
mod tests;
