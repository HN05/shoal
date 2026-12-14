//! The decisions of a conversion: pure functions of where it stands, its
//! record and an event, which return its next state, its record's change
//! and the step that follows.
use super::pending::{Pending, Restart, ToAgent, ToChat, ToWorkspace};
use super::steps::{HandoffState, Step, ToWorkspaceState};
use crate::spaces::sessions::Leaving;

/// What happens to a conversion: a step's result, or a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The new workspace's preparation `0` started.
    PreparationStarted(&'a str),
    /// The preparation `operation` ended, its post-setup hook failing with
    /// `hook_failure` when it did.
    PreparationEnded {
        operation: &'a str,
        hook_failure: Option<&'a str>,
    },
    /// A stop keeps the agent that carries on down until `shoal resume`.
    Held,
    /// The step that follows is due: the agent's turn ended and the new
    /// place is ready, a stop hands the agent over now, or a chat is given
    /// back.
    Proceed,
    /// The new workspace's worktree was not made.
    WorktreeFailed,
    /// Cancel the conversion.
    Cancel,
    /// Giving the chat back failed, which is not tried again.
    UndoFailed,
    /// The workspace went back to preparing, as a retried creation or
    /// setup takes it.
    PreparationRetried,
    /// The hand-off into a chat read the agent whose work carries on there.
    Leaving(Option<&'a Leaving>),
    WorkspaceReplaced {
        restore_queued: bool,
    },
    HandedOver(Option<&'a Restart>),
}

/// What a decision changes, and the step the shell carries out after the
/// commit.
#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    /// The record, when the decision changed it.
    pub record: Option<Pending>,
    pub effect: Option<Effect>,
}

/// Where the conversion goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(Step),
    /// It is over, with nothing left to undo.
    Finish,
}

/// The step that follows a decision, recorded as the state it moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Hand the agent or the work over to the new place.
    HandOver,
    /// Remove the new workspace's worktree and give the chat back, once
    /// its preparation is over.
    GiveChatBack,
    /// Restart the agent in the new place as [`follows`] decides, then
    /// forget the conversion.
    Restart,
}

impl Decision {
    fn stay() -> Self {
        Self {
            next: Next::Stay,
            record: None,
            effect: None,
        }
    }

    fn to(step: Step, effect: Option<Effect>) -> Self {
        Self {
            next: Next::Move(step),
            record: None,
            effect,
        }
    }

    fn recording(record: Pending) -> Self {
        Self {
            record: Some(record),
            ..Self::stay()
        }
    }

    fn finish() -> Self {
        Self {
            next: Next::Finish,
            ..Self::stay()
        }
    }
}

/// How `event` changes the conversion that stands at `step` and carries
/// `pending`.
pub fn decide(step: &Step, pending: &Pending, event: &Event<'_>) -> Decision {
    match (step, pending) {
        (Step::ToWorkspace(state), Pending::Workspace(to)) => to_workspace(*state, to, event),
        (Step::ToChat(state), Pending::Chat(to)) => to_chat(*state, to, event),
        (Step::ToAgent(state), Pending::Agent(to)) => to_agent(*state, to, event),
        // A record that is not its kind's is refused when read.
        _ => Decision::stay(),
    }
}

/// Its point of no return is its worktree's creation: a worktree that
/// failed gives the chat back, since nothing ran there. Once the worktree
/// exists, a cancel lets the conversion go on, and the workspace waits for
/// its setup, or for the repair of a setup a cancel cut off.
fn to_workspace(state: ToWorkspaceState, to: &ToWorkspace, event: &Event<'_>) -> Decision {
    use ToWorkspaceState::{
        Creating, HandingOver, Prepared, Preparing, Repairing, Restarting, Undoing,
    };
    let moved = |state| Step::ToWorkspace(state);
    match (state, event) {
        (Creating, Event::PreparationStarted(operation)) => Decision {
            record: Some(Pending::Workspace(ToWorkspace {
                preparation: Some((*operation).to_owned()),
                ..to.clone()
            })),
            ..Decision::to(moved(Preparing), None)
        },
        // One a stop began handing over keeps how its preparation ended,
        // which its hand-over reads.
        (
            Creating | Preparing | Prepared | HandingOver,
            Event::PreparationEnded {
                operation,
                hook_failure,
            },
        ) if (to.preparation.as_deref()).is_none_or(|recorded| recorded == *operation) => {
            let next = match state {
                HandingOver => Next::Stay,
                _ => Next::Move(moved(Prepared)),
            };
            Decision {
                next,
                record: Some(Pending::Workspace(ToWorkspace {
                    preparation: Some((*operation).to_owned()),
                    hook_failure: hook_failure.map(str::to_owned),
                    ..to.clone()
                })),
                effect: None,
            }
        }
        (Creating, Event::WorktreeFailed) | (Undoing, Event::Proceed) => {
            Decision::to(moved(Undoing), Some(Effect::GiveChatBack))
        }
        // When the chat cannot be given back, or a retry takes the workspace
        // over, the workspace stays and the conversion waits for its
        // repair. It never turns back from then on, so nothing removes
        // what a retry made.
        (Undoing, Event::UndoFailed | Event::PreparationRetried) => {
            Decision::to(moved(Repairing), None)
        }
        (Creating | Preparing | Prepared | HandingOver | Repairing, Event::Proceed) => {
            Decision::to(moved(HandingOver), Some(Effect::HandOver))
        }
        // A stop that held the agent keeps it stopped, unless its post-setup
        // hook failed, which the restart's step tells the user of.
        (HandingOver, Event::HandedOver(Some(restart)))
            if !to.held || to.hook_failure.is_some() =>
        {
            Decision {
                record: Some(Pending::Workspace(ToWorkspace {
                    restart: Some(Box::new((*restart).clone())),
                    ..to.clone()
                })),
                ..Decision::to(moved(Restarting), Some(Effect::Restart))
            }
        }
        (HandingOver, Event::HandedOver(_)) => Decision::finish(),
        (Restarting, Event::Proceed) => Decision::to(moved(Restarting), Some(Effect::Restart)),
        (_, Event::Held) => Decision::recording(Pending::Workspace(ToWorkspace {
            held: true,
            ..to.clone()
        })),
        _ => Decision::stay(),
    }
}

/// Whether giving the chat back may hold its workspace for removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiveBack {
    Hold,
    /// A retried creation or setup took the workspace over, and the
    /// conversion no longer gives the chat back.
    TakenOver,
    /// These executions of the workspace, besides the chat's agent, still
    /// run, whose records giving the chat back would forget.
    Busy(Vec<String>),
}

/// Whether the conversion, which stands at `step`, may hold its workspace
/// to give the chat back, while the workspace records `others`, its
/// executions besides the chat's agent.
pub fn give_back(step: Option<Step>, others: Vec<String>) -> GiveBack {
    if step != Some(Step::ToWorkspace(ToWorkspaceState::Undoing)) {
        return GiveBack::TakenOver;
    }
    match others.is_empty() {
        true => GiveBack::Hold,
        false => GiveBack::Busy(others),
    }
}

/// Its point of no return is the hand-off: until then, nothing has
/// changed, and a cancel only forgets it. The chat restarts its agent even
/// when a stop held it, since its restart keeps the session that carries
/// on, which the removal's commit could not.
fn to_chat(state: HandoffState, to: &ToChat, event: &Event<'_>) -> Decision {
    let moved = Step::ToChat;
    match (state, event) {
        (HandoffState::HandingOff, Event::Leaving(leaving)) => {
            Decision::recording(Pending::Chat(ToChat {
                leaving: leaving.cloned().map(Box::new),
                ..to.clone()
            }))
        }
        (HandoffState::HandingOff, Event::WorkspaceReplaced { restore_queued }) => Decision {
            record: (to.held && *restore_queued).then(|| {
                Pending::Chat(ToChat {
                    held: false,
                    ..to.clone()
                })
            }),
            ..Decision::to(moved(HandoffState::Restarting), Some(Effect::Restart))
        },
        _ => {
            let held = || {
                Pending::Chat(ToChat {
                    held: true,
                    ..to.clone()
                })
            };
            after_turn(state, event, held, moved)
        }
    }
}

/// As [`to_chat`]. The switch of a stopped agent hands its work over
/// from where it waits.
fn to_agent(state: HandoffState, to: &ToAgent, event: &Event<'_>) -> Decision {
    let moved = Step::ToAgent;
    match (state, event) {
        (HandoffState::Waiting | HandoffState::HandingOff, Event::HandedOver(Some(restart)))
            if !to.held =>
        {
            Decision {
                record: Some(Pending::Agent(ToAgent {
                    restart: Some(Box::new((*restart).clone())),
                    ..to.clone()
                })),
                ..Decision::to(moved(HandoffState::Restarting), Some(Effect::Restart))
            }
        }
        (HandoffState::Waiting | HandoffState::HandingOff, Event::HandedOver(_)) => {
            Decision::finish()
        }
        _ => {
            let held = || {
                Pending::Agent(ToAgent {
                    held: true,
                    ..to.clone()
                })
            };
            after_turn(state, event, held, moved)
        }
    }
}

/// A conversion that acts once the agent's turn ends: `held` gives its
/// record once a stop held it, and `moved` its step at a state.
fn after_turn(
    state: HandoffState,
    event: &Event<'_>,
    held: impl FnOnce() -> Pending,
    moved: fn(HandoffState) -> Step,
) -> Decision {
    match (state, event) {
        (_, Event::Held) => Decision::recording(held()),
        (HandoffState::Restarting, Event::Proceed) => {
            Decision::to(moved(HandoffState::Restarting), Some(Effect::Restart))
        }
        (_, Event::Proceed) => {
            Decision::to(moved(HandoffState::HandingOff), Some(Effect::HandOver))
        }
        (HandoffState::Waiting, Event::Cancel) => Decision::finish(),
        _ => Decision::stay(),
    }
}

/// What the restart of a handed-over agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follows {
    /// Restart it in the new place, a chat saving first the session that
    /// carries on.
    Restart,
    /// A chat saves the session that carries on, which stays stopped for
    /// `shoal resume`, as the stop that held it asked.
    KeepStopped,
    /// The new workspace's post-setup hook failed: tell the user, who
    /// resumes the agent once it is repaired.
    TellHookFailure,
    /// A restore of the space's agent waits in the queue or runs, as a
    /// restart that a crash cut off before its end left it.
    Restarted,
}

/// What the restart of the agent `pending` hands over does, while the
/// space's agent is `present`: queued to start, or running.
pub fn follows(pending: &Pending, present: bool) -> Follows {
    if present {
        return Follows::Restarted;
    }
    match pending {
        Pending::Workspace(ToWorkspace {
            hook_failure: Some(_),
            ..
        }) => Follows::TellHookFailure,
        Pending::Workspace(ToWorkspace { held: true, .. })
        | Pending::Chat(ToChat { held: true, .. })
        | Pending::Agent(ToAgent { held: true, .. }) => Follows::KeepStopped,
        _ => Follows::Restart,
    }
}

#[cfg(test)]
mod tests;
