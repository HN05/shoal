//! A preparation takes its steps in order: the worktree, setup, the PR's
//! link, the post-setup hook and the agent's queuing. Until its agent is
//! queued, a failure or a cancel stops it, and the workspace keeps what the
//! steps before left, which a retried preparation goes on from. From the
//! queuing on, it finishes. A daemon restart and the loss of its worker
//! make the same recovery decision.
use anyhow::{Context, Result, ensure};
use shoal_protocol::executions::ExecutionKind;
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::protocol::operations::preparation::{
    PreparationAction, PreparationEvent, PreparationStep,
};

use super::record::{PreparationRecord, PreparationState};
use crate::starts::waiting::records::StoredSteps;

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// Its worker reported that it began, or how a step went.
    Worker(&'a PreparationEvent),
    Cancel,
    /// The daemon restarted, and recovers the preparation with a worker
    /// it has yet to reserve.
    Restarted {
        agent_taken: bool,
    },
    /// Its worker exited before the preparation ended, as a killed worker
    /// does, and this daemon run recovers it.
    Lost {
        agent_taken: bool,
    },
}

/// What the workspace's record says when a decision reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// Its worktree has yet to be created.
    pub pending: bool,
    pub ready: bool,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    pub record: Option<PreparationRecord>,
    /// Whether the worker is interrupted, as a cancel stops the step under
    /// way.
    pub interrupt: bool,
}

#[derive(Debug, Clone)]
pub enum Next {
    Stay,
    Move(PreparationState),
    /// It ended, and its operation is forgotten.
    End(Ending),
}

#[derive(Debug, Clone)]
pub enum Ending {
    Prepared,
    Failed(Failure),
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

    fn with(self, record: PreparationRecord) -> Self {
        Self {
            record: Some(record),
            ..self
        }
    }
}

/// How `event` changes the preparation of `record` that stands at `state`,
/// in a workspace of the facts `workspace`. A preparation whose space is no
/// longer a workspace, as after its conversion to a chat, ends failed.
pub fn decide(
    state: PreparationState,
    record: &PreparationRecord,
    event: &Event<'_>,
    workspace: Option<Facts>,
) -> Result<Decision> {
    let Some(facts) = workspace else {
        return Ok(Decision {
            interrupt: matches!(event, Event::Cancel),
            ..Decision::end(Ending::Failed(gone()))
        });
    };
    match event {
        Event::Restarted { agent_taken } => {
            let resumed = PreparationRecord {
                worker: None,
                resumed: true,
                ..record.clone()
            };
            let decision = recovered(state, &resumed, *agent_taken);
            Ok(Decision {
                record: decision.record.or(Some(resumed)),
                ..decision
            })
        }
        Event::Lost { agent_taken } => Ok(recovered(state, record, *agent_taken)),
        Event::Cancel => Ok(cancelled(state, record)),
        Event::Worker(event) => reported(state, record, event, facts),
    }
}

/// How the preparation of `record` goes on without the worker that carried
/// out the step of `state`, which may have had its effect. A queuing whose
/// agent has its place in the workspace, as `agent_taken` says, is done, so
/// the next worker queues no second agent. A cancel recorded before the
/// queuing stops the preparation as the failure of the interrupted step
/// would. The next worker repeats any other step.
fn recovered(state: PreparationState, record: &PreparationRecord, agent_taken: bool) -> Decision {
    use PreparationState::{Creating, Deferring, Linking, Queuing, RunningHook, SettingUp};
    match state {
        Queuing if agent_taken => Decision::end(Ending::Prepared),
        Creating | SettingUp | Linking | RunningHook if record.cancelled => {
            stopped(state, record, cancellation())
        }
        PreparationState::Starting | Creating | SettingUp | Linking | RunningHook => {
            Decision::stay()
        }
        Queuing | Deferring => Decision::stay(),
    }
}

/// Whether `worker` is the worker that carries out the preparation of
/// `record`, whose reports alone the preparation takes.
pub fn carries(record: &PreparationRecord, worker: &str) -> bool {
    record.worker.as_deref() == Some(worker)
}

/// Until the agent is queued, a cancel interrupts the step under way, whose
/// report then stops the preparation. From the queuing on, the preparation
/// finishes, as does one that already leaves its agent in the queue.
fn cancelled(state: PreparationState, record: &PreparationRecord) -> Decision {
    use PreparationState::{
        Creating, Deferring, Linking, Queuing, RunningHook, SettingUp, Starting,
    };
    match state {
        Queuing | Deferring => Decision::stay(),
        Starting | Creating | SettingUp | Linking | RunningHook => Decision {
            interrupt: true,
            ..Decision::stay().with(PreparationRecord {
                cancelled: true,
                ..record.clone()
            })
        },
    }
}

/// How the worker's report changes the preparation. A worker that began
/// takes the step the preparation stands at, which a resumed one repeats.
fn reported(
    state: PreparationState,
    record: &PreparationRecord,
    event: &PreparationEvent,
    facts: Facts,
) -> Result<Decision> {
    use PreparationState::{Deferring, Queuing, Starting};
    let (step, failure) = match event {
        PreparationEvent::Begun if state == Starting => {
            return Ok(advanced(first(&record.steps, facts), record));
        }
        PreparationEvent::Begun => return Ok(Decision::stay()),
        PreparationEvent::Done { step, .. } => (*step, None),
        PreparationEvent::Failed { step, failure } => (*step, Some(failure)),
    };
    let awaited = step_of(state)
        .with_context(|| format!("the preparation has yet to begin its {step} step"))?;
    ensure!(
        step == awaited,
        "the preparation waits to {awaited}, not for the result of its {step} step"
    );
    Ok(match (state, failure) {
        (Deferring, _) => Decision::end(Ending::Failed(deferred_failure(record))),
        (_, Some(failure)) => stopped(state, record, failure.clone()),
        (Queuing, None) => Decision::end(Ending::Prepared),
        (_, None) => advanced(following(state, &record.steps, facts), record),
    })
}

/// The preparation of `record` as it goes on to `next`, the step it takes
/// next: prepared without one, and stopped before it where a cancel came
/// first.
fn advanced(next: Option<PreparationState>, record: &PreparationRecord) -> Decision {
    match next {
        None => Decision::end(Ending::Prepared),
        Some(next) if record.cancelled => stopped(next, record, cancellation()),
        Some(next) => Decision::to(Next::Move(next)),
    }
}

/// The preparation of `record` as `failure` stops it at the step of `at`.
/// A worktree or setup that did not finish leaves the agent that was to
/// start there in the queue, for a retried setup.
fn stopped(at: PreparationState, record: &PreparationRecord, failure: Failure) -> Decision {
    let before_ready = matches!(at, PreparationState::Creating | PreparationState::SettingUp);
    match before_ready && record.steps.launch().is_some() {
        true => Decision::to(Next::Move(PreparationState::Deferring)).with(PreparationRecord {
            failure: Some(failure.into()),
            ..record.clone()
        }),
        false => Decision::end(Ending::Failed(failure)),
    }
}

const ORDER: [PreparationState; 5] = [
    PreparationState::Creating,
    PreparationState::SettingUp,
    PreparationState::Linking,
    PreparationState::RunningHook,
    PreparationState::Queuing,
];

/// The first step `steps` take in a workspace of `facts`.
fn first(steps: &StoredSteps, facts: Facts) -> Option<PreparationState> {
    (ORDER.into_iter()).find(|state| takes(*state, steps, facts.pending, false))
}

/// The step `steps` take once the step of `state` is done. A new worktree
/// without setup to run is ready already, and skips setup.
fn following(
    state: PreparationState,
    steps: &StoredSteps,
    facts: Facts,
) -> Option<PreparationState> {
    let created_ready = state == PreparationState::Creating && facts.ready;
    let mut later = ORDER.into_iter().skip_while(|step| *step != state).skip(1);
    later.find(|step| takes(*step, steps, false, created_ready))
}

fn takes(state: PreparationState, steps: &StoredSteps, pending: bool, created_ready: bool) -> bool {
    match state {
        PreparationState::Creating => pending,
        PreparationState::SettingUp => steps.setup && !created_ready,
        PreparationState::Linking => steps.pr.is_some(),
        PreparationState::RunningHook => steps.post_setup,
        PreparationState::Queuing => steps.agent.is_some(),
        PreparationState::Starting | PreparationState::Deferring => false,
    }
}

/// Whether a preparation of the steps `running` that stands at `state`
/// still does everything a request of `asked` wants, so that the request
/// follows it. A step it finished is no longer the request's. A request
/// that starts an agent is never covered: its launch is its own. Neither is
/// one from an execution of the kind `asker` that a preparation's step
/// runs, which would wait for itself.
pub fn covers(
    state: PreparationState,
    running: &StoredSteps,
    asked: &StoredSteps,
    asker: Option<ExecutionKind>,
) -> bool {
    let ahead =
        |step: PreparationState| takes(step, running, false, false) && !finished(state, step);
    let links = asked.pr.is_none() || (asked.pr == running.pr && ahead(PreparationState::Linking));
    asked.launch().is_none()
        && asker != Some(ExecutionKind::Setup)
        && links
        && (!asked.setup || ahead(PreparationState::SettingUp))
        && (!asked.post_setup || ahead(PreparationState::RunningHook))
}

/// Whether a preparation that stands at `state` is past `step`. One that
/// leaves its agent waiting takes no further step.
fn finished(state: PreparationState, step: PreparationState) -> bool {
    let position = |of: PreparationState| ORDER.iter().position(|ordered| *ordered == of);
    match state {
        PreparationState::Starting => false,
        PreparationState::Deferring => true,
        state => position(state) > position(step),
    }
}

/// The step the worker takes while the preparation stands at `state`; none
/// before it began.
pub fn step_of(state: PreparationState) -> Option<PreparationStep> {
    Some(match state {
        PreparationState::Starting => return None,
        PreparationState::Creating => PreparationStep::Create,
        PreparationState::SettingUp => PreparationStep::SetUp,
        PreparationState::Linking => PreparationStep::Link,
        PreparationState::RunningHook => PreparationStep::RunHook,
        PreparationState::Queuing => PreparationStep::Queue,
        PreparationState::Deferring => PreparationStep::Defer,
    })
}

/// The step the worker takes while the preparation of `record` stands at
/// `state`.
pub fn action(state: PreparationState, record: &PreparationRecord) -> Result<PreparationAction> {
    let steps = &record.steps;
    let launch = || {
        let launch = steps.launch().cloned();
        launch.with_context(|| format!("the preparation {state} has no agent"))
    };
    Ok(match state {
        PreparationState::Starting => anyhow::bail!("the preparation has yet to begin"),
        PreparationState::Creating => PreparationAction::Create,
        PreparationState::SettingUp => PreparationAction::SetUp {
            for_agent: steps.launch().is_some(),
        },
        PreparationState::Linking => PreparationAction::Link {
            pr: (steps.pr.clone()).context("the preparation links no PR")?,
        },
        PreparationState::RunningHook => PreparationAction::RunHook,
        PreparationState::Queuing => PreparationAction::Queue {
            launch: (steps.agent.clone()).context("the preparation queues no agent")?,
        },
        PreparationState::Deferring => PreparationAction::Defer {
            launch: Box::new(launch()?),
            pr: steps.pr.clone(),
        },
    })
}

fn cancellation() -> Failure {
    Failure::Failed {
        message: "the operation was cancelled".to_owned(),
    }
}

fn gone() -> Failure {
    Failure::Failed {
        message: "the space is no longer a workspace".to_owned(),
    }
}

/// Why a preparation that left its agent in the queue failed.
fn deferred_failure(record: &PreparationRecord) -> Failure {
    let failure = record.failure.clone().map(Failure::from);
    failure.unwrap_or_else(|| Failure::Failed {
        message: "the preparation's worktree or setup did not finish".to_owned(),
    })
}

#[cfg(test)]
mod tests;
