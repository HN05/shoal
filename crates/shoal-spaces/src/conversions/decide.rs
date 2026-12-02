//! The decisions of a conversion: pure functions of where it stands, its
//! record and an event, which return its next state, its record's change
//! and the step that follows.
use super::pending::{Pending, ToAgent, ToChat, ToWorkspace};
use super::steps::{HandoffState, Step, ToWorkspaceState};
use crate::state::WorkspaceState;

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
    /// place is ready, a stop hands the agent over now, or the preparation
    /// of a workspace that goes is over.
    Proceed,
    /// The new workspace's worktree was not made.
    WorktreeFailed,
    /// Cancel the conversion.
    Cancel,
}

/// What the decision's transaction read of the space besides its
/// conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Observed {
    /// Its workspace got past its setup, after which its post-setup hook
    /// and commands may run there.
    pub past_setup: bool,
}

/// Whether a workspace in `state` got past its setup: it left the states
/// its creation and setup hold it in.
pub fn past_setup(state: WorkspaceState) -> bool {
    !matches!(state, WorkspaceState::Preparing | WorkspaceState::Failed)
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
}

/// How `event` changes the conversion that stands at `step` and carries
/// `pending`, in the space as `observed`.
pub fn decide(step: &Step, pending: &Pending, event: &Event<'_>, observed: Observed) -> Decision {
    match (step, pending) {
        (Step::ToWorkspace(state), Pending::Workspace(to)) => {
            to_workspace(*state, to, event, observed)
        }
        (Step::ToChat(state), Pending::Chat(to)) => to_chat(*state, to, event),
        (Step::ToAgent(state), Pending::Agent(to)) => to_agent(*state, to, event),
        // A record that is not its kind's is refused when read.
        _ => Decision::stay(),
    }
}

/// It turns back only while its workspace has not got past its setup:
/// until then, nothing but its preparation ran there. A cancel or a
/// worktree that failed then gives the chat back. Once the workspace got
/// past its setup, a cancel lets the conversion go on, and a chat being
/// given back is handed over instead.
fn to_workspace(
    state: ToWorkspaceState,
    to: &ToWorkspace,
    event: &Event<'_>,
    observed: Observed,
) -> Decision {
    use ToWorkspaceState::{Creating, HandingOver, Prepared, Preparing, Undoing};
    let moved = |state| Step::ToWorkspace(state);
    let undone = !observed.past_setup;
    match (state, event) {
        (Creating, Event::PreparationStarted(operation)) => Decision {
            record: Some(Pending::Workspace(ToWorkspace {
                preparation: Some((*operation).to_owned()),
                ..to.clone()
            })),
            ..Decision::to(moved(Preparing), None)
        },
        (
            Creating | Preparing | Prepared,
            Event::PreparationEnded {
                operation,
                hook_failure,
            },
        ) if (to.preparation.as_deref()).is_none_or(|recorded| recorded == *operation) => {
            Decision {
                record: Some(Pending::Workspace(ToWorkspace {
                    preparation: Some((*operation).to_owned()),
                    hook_failure: hook_failure.map(str::to_owned),
                    ..to.clone()
                })),
                ..Decision::to(moved(Prepared), None)
            }
        }
        (Creating | Preparing | Prepared, Event::Cancel | Event::WorktreeFailed) if undone => {
            Decision::to(moved(Undoing), Some(Effect::GiveChatBack))
        }
        (Undoing, Event::Proceed) if undone => {
            Decision::to(moved(Undoing), Some(Effect::GiveChatBack))
        }
        (Creating | Preparing | Prepared | HandingOver | Undoing, Event::Proceed) => {
            Decision::to(moved(HandingOver), Some(Effect::HandOver))
        }
        _ => Decision::stay(),
    }
}

/// Its point of no return is the hand-off: until then, nothing has
/// changed, and a cancel only forgets it.
fn to_chat(state: HandoffState, to: &ToChat, event: &Event<'_>) -> Decision {
    let held = || {
        Pending::Chat(ToChat {
            held: true,
            ..to.clone()
        })
    };
    after_turn(state, event, held, Step::ToChat)
}

/// As [`to_chat`].
fn to_agent(state: HandoffState, to: &ToAgent, event: &Event<'_>) -> Decision {
    let held = || {
        Pending::Agent(ToAgent {
            held: true,
            ..to.clone()
        })
    };
    after_turn(state, event, held, Step::ToAgent)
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
        (_, Event::Proceed) => {
            Decision::to(moved(HandoffState::HandingOff), Some(Effect::HandOver))
        }
        (HandoffState::Waiting, Event::Cancel) => Decision {
            next: Next::Finish,
            ..Decision::stay()
        },
        _ => Decision::stay(),
    }
}

#[cfg(test)]
mod tests;
