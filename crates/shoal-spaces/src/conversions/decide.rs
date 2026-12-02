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
    /// The preparation `operation` ended, having `set_up` the workspace
    /// when its setup succeeded, and its post-setup hook failing with
    /// `hook_failure` when it did.
    PreparationEnded {
        operation: &'a str,
        set_up: bool,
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
    /// The workspace's lifecycle moved, which the decision reads.
    WorkspaceMoved,
}

/// What the decision's transaction read of the space besides its
/// conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Observed {
    /// Its workspace got past its setup, after which its post-setup hook
    /// and commands may run there.
    pub past_setup: bool,
}

/// Whether a workspace in `state` got past its setup: it holds a state
/// only a ready workspace reaches. A removal's hold, as a chat being given
/// back takes, does not count.
pub fn past_setup(state: WorkspaceState) -> bool {
    match state {
        WorkspaceState::Ready
        | WorkspaceState::Stopping
        | WorkspaceState::Reconciling
        | WorkspaceState::Restoring
        | WorkspaceState::Updating => true,
        WorkspaceState::Preparing | WorkspaceState::Removing | WorkspaceState::Failed => false,
    }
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
/// worktree that failed then gives the chat back. The record keeps that
/// the workspace got past its setup once a decision sees it, since a
/// later failure returns it to a state that does not show it. From then
/// on, a cancel lets the conversion go on, and a chat being given back is
/// handed over instead.
fn to_workspace(
    state: ToWorkspaceState,
    to: &ToWorkspace,
    event: &Event<'_>,
    observed: Observed,
) -> Decision {
    let past_setup = to.past_setup || observed.past_setup;
    let decision = to_workspace_step(state, to, event, past_setup);
    match past_setup && !to.past_setup {
        true => keeping_past_setup(decision, to),
        false => decision,
    }
}

/// `decision`, whose record keeps that the workspace got past its setup.
fn keeping_past_setup(decision: Decision, to: &ToWorkspace) -> Decision {
    let record = match decision.record {
        Some(Pending::Workspace(changed)) => changed,
        _ => to.clone(),
    };
    Decision {
        record: Some(Pending::Workspace(ToWorkspace {
            past_setup: true,
            ..record
        })),
        ..decision
    }
}

/// [`to_workspace`] once it knows whether the workspace got `past_setup`.
fn to_workspace_step(
    state: ToWorkspaceState,
    to: &ToWorkspace,
    event: &Event<'_>,
    past_setup: bool,
) -> Decision {
    use ToWorkspaceState::{Creating, HandingOver, Prepared, Preparing, Undoing};
    let moved = |state| Step::ToWorkspace(state);
    match (state, event) {
        (Creating, Event::PreparationStarted(operation)) => Decision {
            record: Some(Pending::Workspace(ToWorkspace {
                preparation: Some((*operation).to_owned()),
                ..to.clone()
            })),
            ..Decision::to(moved(Preparing), None)
        },
        // A chat being given back, or one a stop began handing over, keeps
        // how its preparation ended, which its hand-over reads.
        (
            Creating | Preparing | Prepared | HandingOver | Undoing,
            Event::PreparationEnded {
                operation,
                set_up,
                hook_failure,
            },
        ) if (to.preparation.as_deref()).is_none_or(|recorded| recorded == *operation) => {
            let next = match state {
                HandingOver | Undoing => Next::Stay,
                _ => Next::Move(moved(Prepared)),
            };
            Decision {
                next,
                record: Some(Pending::Workspace(ToWorkspace {
                    preparation: Some((*operation).to_owned()),
                    hook_failure: hook_failure.map(str::to_owned),
                    past_setup: to.past_setup || *set_up,
                    ..to.clone()
                })),
                effect: None,
            }
        }
        (Creating | Preparing | Prepared, Event::Cancel | Event::WorktreeFailed) if !past_setup => {
            Decision::to(moved(Undoing), Some(Effect::GiveChatBack))
        }
        (Undoing, Event::Proceed) if !past_setup => {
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
