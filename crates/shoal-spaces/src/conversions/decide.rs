use super::pending::{Pending, Restart, ToAgent, ToChat, ToDirectory, ToWorkspace};
use super::steps::{HandoffState, Step, ToWorkspaceState};
use crate::spaces::sessions::Leaving;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    PreparationStarted(&'a str),
    PreparationEnded {
        operation: &'a str,
        hook_failure: Option<&'a str>,
    },
    Held,
    Proceed,
    WorktreeFailed,
    Cancel,
    UndoFailed,
    PreparationRetried,
    Leaving(Option<&'a Leaving>),
    WorkspaceReplaced {
        restore_queued: bool,
    },
    HandedOver(Option<&'a Restart>),
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub next: Next,
    pub record: Option<Pending>,
    pub effect: Option<Effect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(Step),
    Finish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    HandOver,
    GiveChatBack,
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

pub fn decide(step: &Step, pending: &Pending, event: &Event<'_>) -> Decision {
    match (step, pending) {
        (Step::ToWorkspace(state), Pending::Workspace(to)) => to_workspace(*state, to, event),
        (Step::ToChat(state), Pending::Chat(to)) => to_chat(*state, to, event),
        (Step::ToAgent(state), Pending::Agent(to)) => to_agent(*state, to, event),
        (Step::ToDirectory(state), Pending::Directory(to)) => to_directory(*state, to, event),
        // A record that is not its kind's is refused when read.
        _ => Decision::stay(),
    }
}

/// The point of no return of a chat's conversion into a workspace is its
/// worktree's creation: a worktree that failed gives the chat back, since
/// nothing ran there. Once the worktree exists, a cancel lets the conversion go
/// on, and the workspace waits for its setup, or for the repair of a setup a
/// cancel cut off.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiveBack {
    Hold,
    TakenOver,
    Busy(Vec<String>),
}

pub fn give_back(step: Option<Step>, others: Vec<String>) -> GiveBack {
    if step != Some(Step::ToWorkspace(ToWorkspaceState::Undoing)) {
        return GiveBack::TakenOver;
    }
    match others.is_empty() {
        true => GiveBack::Hold,
        false => GiveBack::Busy(others),
    }
}

/// The point of no return of a workspace's conversion into a chat is the
/// hand-off: until then, nothing has changed, and a cancel only forgets it. The
/// chat restarts its agent even when a stop held it, since its restart keeps
/// the session that carries on, which the removal's commit could not.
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

fn to_agent(state: HandoffState, to: &ToAgent, event: &Event<'_>) -> Decision {
    let restarted = |restart: &Restart| {
        Pending::Agent(ToAgent {
            restart: Some(Box::new(restart.clone())),
            ..to.clone()
        })
    };
    let held = || {
        Pending::Agent(ToAgent {
            held: true,
            ..to.clone()
        })
    };
    handed_off(state, event, to.held, (restarted, held), Step::ToAgent)
}

fn to_directory(state: HandoffState, to: &ToDirectory, event: &Event<'_>) -> Decision {
    let restarted = |restart: &Restart| {
        Pending::Directory(ToDirectory {
            restart: Some(Box::new(restart.clone())),
            ..to.clone()
        })
    };
    let held = || {
        Pending::Directory(ToDirectory {
            held: true,
            ..to.clone()
        })
    };
    handed_off(state, event, to.held, (restarted, held), Step::ToDirectory)
}

/// A switch of the agent or of its directory restarts the agent from the
/// session the hand-off saved, unless a stop held it.
fn handed_off(
    state: HandoffState,
    event: &Event<'_>,
    held: bool,
    (restarted, kept): (impl FnOnce(&Restart) -> Pending, impl FnOnce() -> Pending),
    moved: fn(HandoffState) -> Step,
) -> Decision {
    match (state, event) {
        (HandoffState::Waiting | HandoffState::HandingOff, Event::HandedOver(Some(restart)))
            if !held =>
        {
            Decision {
                record: Some(restarted(restart)),
                ..Decision::to(moved(HandoffState::Restarting), Some(Effect::Restart))
            }
        }
        (HandoffState::Waiting | HandoffState::HandingOff, Event::HandedOver(_)) => {
            Decision::finish()
        }
        _ => after_turn(state, event, kept, moved),
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follows {
    Restart,
    KeepStopped,
    TellHookFailure,
    /// A restore of the space's agent waits in the queue or runs, as a restart
    /// that a crash cut off before its end left it.
    Restarted,
}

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
        | Pending::Agent(ToAgent { held: true, .. })
        | Pending::Directory(ToDirectory { held: true, .. }) => Follows::KeepStopped,
        _ => Follows::Restart,
    }
}

#[cfg(test)]
mod tests;
