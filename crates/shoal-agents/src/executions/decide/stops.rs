//! What a stop of a connected execution sends its wrapper, how a stop
//! cancels a waiting restore, and whether the wrapper's exit is a stop's.
use shoal_protocol::agent_ends::EndCause;

use super::connection::Execution;
use super::records::Records;
use crate::control::ProtectionExt as _;
use crate::executions::{ExecutionKind, StopRequest};
use crate::model::Protection;
use crate::protocol::Control;
use crate::saved_agents::pauses::Halt;

/// The stop asked of a connected execution's wrapper: by its connection,
/// or, for a reattached wrapper, by the previous daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedStop {
    /// None: an exit ends the agent for a stop only once the wrapper saved
    /// it unasked, as it does when its own session ends.
    None,
    /// A stop that saves the agent, which the wrapper does as it pauses.
    Saving,
    /// A stop that saves nothing, whose end keeps no session either way.
    NotSaving,
}

impl AskedStop {
    /// The stop whose control or request `saves` its agent or not.
    pub fn of(saves: bool) -> Self {
        match saves {
            true => Self::Saving,
            false => Self::NotSaving,
        }
    }
}

/// Whether the wrapper's reported exit ends its agent for a stop, rather
/// than as its own exit, which keeps its session: `saved` says the wrapper
/// saved its agent as stopped. A stop that saves the agent counts only once
/// it was saved, since a wrapper whose command had already exited ignores
/// the stop.
pub fn ends_for_stop(asked: AskedStop, saved: bool) -> bool {
    match asked {
        AskedStop::None | AskedStop::Saving => saved,
        AskedStop::NotSaving => true,
    }
}

/// What a stop of a running execution sends its wrapper.
pub(super) enum Chosen {
    /// The daemon shuts down, and the wrapper reattaches to the next one.
    Detach,
    /// The stop, with its cause and whether the wrapper restores its agent
    /// once it paused.
    Stop {
        control: Control,
        cause: Option<EndCause>,
        recovering: bool,
    },
}

/// The control a stop sends: an overload stop, a detach for a daemon
/// shutdown the wrapper outlives, a restart, or the execution's stop
/// request.
pub(super) fn choose(execution: &Execution, records: &Records) -> Chosen {
    // A shutdown the wrapper outlives cancels its agent's protection stop,
    // as a recorded stop request does.
    let detaching = execution.reattach && records.shutting_down;
    if !detaching && let Some(protection) = records.protection() {
        return overload(execution, records, protection);
    }
    // A restart's record outlives a detach, so the next daemon continues it.
    if detaching {
        return Chosen::Detach;
    }
    if records.restarting() {
        return restart();
    }
    let request = records.stop_request();
    Chosen::Stop {
        cause: request.as_ref().map(|request| request.cause.clone()),
        control: requested(execution, request),
        recovering: false,
    }
}

/// Stop an overloaded agent, recovering it when the execution and the
/// policy as the stop reads it allow, so a reload applies to running
/// agents.
fn overload(execution: &Execution, records: &Records, protection: Protection) -> Chosen {
    let recovering =
        execution.recover && (!protection.follows_overload_recovery() || records.recovery_enabled);
    Chosen::Stop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: recovering,
            reason: protection.cause.to_string(),
            protection,
        },
        recovering,
    }
}

/// A restart stops the agent as protection does, so wrappers of every
/// release restore it, and recovers it whatever the overload policy.
fn restart() -> Chosen {
    let protection = Protection::restart();
    Chosen::Stop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: true,
            reason: protection.cause.to_string(),
            protection,
        },
        recovering: true,
    }
}

/// Pause a command whose stop request saves it for `shoal resume`, and stop
/// anything else. Only an agent keeps its place, since only an agent
/// restarts there; any other command ends and returns to its caller.
pub(super) fn requested(execution: &Execution, request: Option<StopRequest>) -> Control {
    let agent = execution.agent;
    let keep_place = agent && request.as_ref().is_some_and(|request| request.keeps_place);
    match request {
        Some(request) if execution.kind == ExecutionKind::Command && request.saves(agent) => {
            Control::Pause {
                removed: request.keeps_removed_agents(),
                shutdown: request.before_shutdown(),
                keep_place,
                reason: request.cause.to_string(),
                cause: request.cause,
            }
        }
        request => Control::Stop {
            cause: request.map(|request| request.cause),
            removed: false,
            keep_place,
        },
    }
}

/// The stop `control` asks of the wrapper, with what it saves of the agent
/// it pauses.
pub(super) fn asked(control: &Control) -> (AskedStop, Option<Halt>) {
    let halt = Halt::sent(control);
    (AskedStop::of(halt.is_some()), halt)
}

/// The stop that refuses the wrapper's request for `error`, with its cause.
pub(super) fn refusal(error: String) -> (Control, EndCause) {
    let cause = EndCause::Refused { error };
    let control = Control::Stop {
        cause: Some(cause.clone()),
        removed: false,
        keep_place: false,
    };
    (control, cause)
}

/// A cancelled restore, as the wrapper hears of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancel {
    /// Why, which the wrapper shows, if the daemon gives a cause.
    pub cause: Option<EndCause>,
    /// Removal cancelled it, and the removal record keeps the agent.
    pub removed: bool,
    /// A stop someone requested cancelled it, rather than Shoal on its own.
    pub requested: bool,
    /// The agent continues in the place it waited in.
    pub keep_place: bool,
}

impl Cancel {
    /// A cancellation Shoal made on its own, for `cause`.
    pub fn because(cause: EndCause) -> Self {
        Self {
            cause: Some(cause),
            removed: false,
            requested: false,
            keep_place: false,
        }
    }

    /// The cancellation of a stop request, such as `shoal stop` or removal.
    pub fn requested(request: Option<StopRequest>) -> Self {
        Self {
            removed: request
                .as_ref()
                .is_some_and(StopRequest::keeps_removed_agents),
            keep_place: request.as_ref().is_some_and(|request| request.keeps_place),
            cause: request.map(|request| request.cause),
            requested: true,
        }
    }

    /// Why Shoal cancelled the restore on its own, which the agent's exit
    /// alert reports; none for a stop someone requested, who knows of it.
    pub fn unrequested_cause(&self) -> Option<&EndCause> {
        self.cause.as_ref().filter(|_| !self.requested)
    }

    /// The control that tells the waiting wrapper.
    pub fn control(self) -> Control {
        Control::Stop {
            cause: self.cause,
            removed: self.removed,
            keep_place: self.keep_place,
        }
    }
}
