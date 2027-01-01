use shoal_protocol::agent_ends::EndCause;

pub use crate::claims::handovers::{HandoverAuthority, HandoverHold};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopPolicy {
    RequireCompleteProof,
    /// The user confirmed that executions without a recorded launch identity
    /// ended once nothing visible survives.
    Acknowledged,
    ForRemoval,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopRequest {
    pub cause: EndCause,
    pub save: Save,
    pub handovers: HandoverHold,
    pub keeps_place: bool,
    pub announced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    Nothing,
    Everything,
    RemovedAgents,
    Shutdown,
}

impl StopRequest {
    pub fn requested(cause: EndCause, save: Save) -> Self {
        Self {
            cause,
            save,
            handovers: HandoverHold::Free,
            keeps_place: false,
            announced: false,
        }
    }

    pub fn within(self, handovers: HandoverHold) -> Self {
        Self { handovers, ..self }
    }

    pub fn manual() -> Self {
        Self::requested(EndCause::UserStop, Save::Everything)
    }

    pub fn queue_cancel() -> Self {
        Self::requested(EndCause::RestoreCancelled, Save::Everything)
    }

    pub fn unrecorded(cause: &EndCause) -> Self {
        let cause = EndCause::Unrecorded {
            cause: Box::new(cause.clone()),
        };
        Self::requested(cause, Save::Everything)
    }

    pub fn moving() -> Self {
        Self::requested(EndCause::Moving, Save::Everything)
    }

    pub fn taken_over() -> Self {
        Self::requested(EndCause::TakenOver, Save::Everything)
    }

    pub fn repair() -> Self {
        Self::requested(EndCause::Repair, Save::Nothing)
    }

    pub fn shutdown(cause: EndCause) -> Self {
        Self::requested(cause, Save::Shutdown)
    }

    pub fn conversion() -> Self {
        Self::requested(EndCause::Conversion, Save::Nothing).keeping_place()
    }

    pub fn handoff() -> Self {
        Self::requested(EndCause::Handoff, Save::Nothing).keeping_place()
    }

    pub fn keeping_place(self) -> Self {
        Self {
            keeps_place: true,
            ..self
        }
    }

    pub fn removal() -> Self {
        Self::requested(EndCause::Removal, Save::Nothing)
    }

    pub fn restorable_removal() -> Self {
        Self::requested(EndCause::Removal, Save::RemovedAgents)
    }

    pub fn announced(self) -> Self {
        Self {
            announced: true,
            ..self
        }
    }

    pub fn announces_removal(&self) -> bool {
        self.cause == EndCause::Removal && self.announced
    }

    pub fn keeps_removed_agents(&self) -> bool {
        self.save == Save::RemovedAgents
    }

    pub fn before_shutdown(&self) -> bool {
        self.save == Save::Shutdown
    }

    pub fn saves(&self, agent: bool) -> bool {
        match self.save {
            Save::Nothing => false,
            Save::Everything | Save::Shutdown => true,
            Save::RemovedAgents => agent,
        }
    }
}
