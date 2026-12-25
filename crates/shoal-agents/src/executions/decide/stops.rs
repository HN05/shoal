use shoal_protocol::agent_ends::EndCause;

use super::connection::Execution;
use super::records::Records;
use crate::control::ProtectionExt as _;
use crate::executions::{ExecutionKind, StopRequest};
use crate::model::Protection;
use crate::protocol::Control;
use crate::saved_agents::pauses::Halt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedStop {
    /// An exit then ends the agent for a stop only once the wrapper saved it
    /// unasked, as it does when its own session ends.
    None,
    Saving,
    NotSaving,
}

impl AskedStop {
    pub fn of(saves: bool) -> Self {
        match saves {
            true => Self::Saving,
            false => Self::NotSaving,
        }
    }
}

/// An exit of the agent's own keeps its session. A stop that saves the agent
/// counts only once it was saved, since a wrapper whose command had already
/// exited ignores the stop.
pub fn ends_for_stop(asked: AskedStop, saved: bool) -> bool {
    match asked {
        AskedStop::None | AskedStop::Saving => saved,
        AskedStop::NotSaving => true,
    }
}

pub(super) enum Chosen {
    Detach,
    Stop {
        control: Control,
        cause: Option<EndCause>,
        recovering: bool,
    },
}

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

/// Reads the policy as the agent stops, so a reload applies to running agents.
fn overload(execution: &Execution, records: &Records, protection: Protection) -> Chosen {
    let recovering =
        execution.recover && (!protection.follows_overload_recovery() || records.recovery_enabled);
    Chosen::Stop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: recovering,
            protection,
        },
        recovering,
    }
}

/// Stops the agent as protection does, so wrappers of every release restore it,
/// and recovers it whatever the overload policy.
fn restart() -> Chosen {
    let protection = Protection::restart();
    Chosen::Stop {
        cause: Some(protection.cause.clone()),
        control: Control::OverloadStop {
            recover: true,
            protection,
        },
        recovering: true,
    }
}

/// Only an agent keeps its place, since only an agent restarts there; any other
/// command ends and returns to its caller.
pub(super) fn requested(execution: &Execution, request: Option<StopRequest>) -> Control {
    let agent = execution.agent;
    let keep_place = agent && request.as_ref().is_some_and(|request| request.keeps_place);
    match request {
        Some(request) if execution.kind == ExecutionKind::Command && request.saves(agent) => {
            Control::Pause {
                removed: request.keeps_removed_agents(),
                shutdown: request.before_shutdown(),
                keep_place,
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

pub(super) fn asked(control: &Control) -> (AskedStop, Option<Halt>) {
    let halt = Halt::sent(control);
    (AskedStop::of(halt.is_some()), halt)
}

pub(super) fn refusal(error: String) -> (Control, EndCause) {
    let cause = EndCause::Refused { error };
    let control = Control::Stop {
        cause: Some(cause.clone()),
        removed: false,
        keep_place: false,
    };
    (control, cause)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancel {
    pub cause: Option<EndCause>,
    /// The removal record keeps the agent.
    pub removed: bool,
    pub requested: bool,
    pub keep_place: bool,
}

impl Cancel {
    pub fn because(cause: EndCause) -> Self {
        Self {
            cause: Some(cause),
            removed: false,
            requested: false,
            keep_place: false,
        }
    }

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

    /// `None` for a stop someone requested, who knows of it.
    pub fn unrequested_cause(&self) -> Option<&EndCause> {
        self.cause.as_ref().filter(|_| !self.requested)
    }

    pub fn control(self) -> Control {
        Control::Stop {
            cause: self.cause,
            removed: self.removed,
            keep_place: self.keep_place,
        }
    }
}
