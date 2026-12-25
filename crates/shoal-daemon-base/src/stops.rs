//! How the daemon stops a space's executions: why, which their wrappers
//! show, what the stop saves for `shoal resume`, and the proof it requires
//! of an execution that disconnected.
use shoal_protocol::agent_ends::EndCause;

/// The proof required after stopping a disconnected execution. Both policies
/// signal only native identity-verified processes and reject owned survivors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopPolicy {
    /// Retain uncertain records; only clear executions proven fully stopped.
    RequireCompleteProof,
    /// As `RequireCompleteProof`, but the user confirmed that executions
    /// without a recorded launch identity ended once nothing visible survives.
    Acknowledged,
    /// Stop verified processes, leaving records for successful workspace removal.
    /// Unrelated or unverifiable processes do not block that removal.
    ForRemoval,
}

/// Why the daemon stops executions, which their wrappers show and save, and
/// what the stop saves for `shoal resume`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopRequest {
    pub cause: EndCause,
    pub save: Save,
    pub handovers: HandoverHold,
    /// The agent continues in the place it ran in, which its wrapper keeps
    /// for the agent's rerun.
    pub keeps_place: bool,
    /// Shoal announces the removal that asked the stop, so the agent's end
    /// needs no alert of its own.
    pub announced: bool,
}

/// Whether a stop runs within a hold of the conversions' hand-overs, as the
/// stops a conversion, a repair or a repository's removal makes do. Handing
/// over the agent of a converting space then takes them no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoverHold {
    Free,
    Held,
}

/// What a stop saves for `shoal resume`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    Nothing,
    /// Agent sessions and interrupted commands.
    Everything,
    /// Agent sessions, which the removed workspace's removal record keeps.
    RemovedAgents,
    /// Agent sessions and interrupted commands, saved before the stop since
    /// the system or the daemon shuts down, with restores that need no user
    /// queued.
    Shutdown,
}

impl StopRequest {
    /// A stop for `cause` that saves `save`.
    pub fn requested(cause: EndCause, save: Save) -> Self {
        Self {
            cause,
            save,
            handovers: HandoverHold::Free,
            keeps_place: false,
            announced: false,
        }
    }

    /// This stop, running within `handovers`.
    pub fn within(self, handovers: HandoverHold) -> Self {
        Self { handovers, ..self }
    }

    /// The stop `shoal stop` requests.
    pub fn manual() -> Self {
        Self::requested(EndCause::UserStop, Save::Everything)
    }

    /// The stop `shoal queue cancel` requests of an agent waiting for its
    /// restore.
    pub fn queue_cancel() -> Self {
        Self::requested(EndCause::RestoreCancelled, Save::Everything)
    }

    /// The stop of an agent protection stops for `cause` that the store
    /// could not record, which saves its session for `shoal resume`.
    pub fn unrecorded(cause: &EndCause) -> Self {
        let cause = EndCause::Unrecorded {
            cause: Box::new(cause.clone()),
        };
        Self::requested(cause, Save::Everything)
    }

    /// The stop of a space's agents before `shoal move --ssh` exports it,
    /// which saves their sessions for the import on the other machine, or
    /// for their restores here when that import fails.
    pub fn moving() -> Self {
        Self::requested(EndCause::Moving, Save::Everything)
    }

    /// The stop of a space's agents before its removal here, since another
    /// machine took the space over while this one was offline, which saves
    /// their sessions in its removal record.
    pub fn taken_over() -> Self {
        Self::requested(EndCause::TakenOver, Save::Everything)
    }

    /// The stop a repair makes, within the hand-overs it holds.
    pub fn repair() -> Self {
        Self::requested(EndCause::Repair, Save::Nothing).within(HandoverHold::Held)
    }

    /// The stop before the system or the daemon shuts down, for `cause`.
    pub fn shutdown(cause: EndCause) -> Self {
        Self::requested(cause, Save::Shutdown)
    }

    /// The agent of a space that moves into another directory, such as a
    /// chat that became a workspace, whose session its conversion keeps to
    /// continue there, within the hand-overs the conversion holds.
    pub fn conversion() -> Self {
        Self::requested(EndCause::Conversion, Save::Nothing)
            .within(HandoverHold::Held)
            .keeping_place()
    }

    /// The agent of a space whose work another agent tool takes over from
    /// the copies of its sessions the handoff made, within the hand-overs
    /// the handoff holds.
    pub fn handoff() -> Self {
        Self::requested(EndCause::Handoff, Save::Nothing)
            .within(HandoverHold::Held)
            .keeping_place()
    }

    /// This stop of an agent that continues in the place it ran in.
    pub fn keeping_place(self) -> Self {
        Self {
            keeps_place: true,
            ..self
        }
    }

    /// Removal of a missing worktree, which keeps no checkpoint or record.
    pub fn removal() -> Self {
        Self::requested(EndCause::Removal, Save::Nothing)
    }

    /// Removal of a chat or an existing worktree, whose removal record keeps
    /// its agents.
    pub fn restorable_removal() -> Self {
        Self::requested(EndCause::Removal, Save::RemovedAgents)
    }

    /// This stop of a removal Shoal announces.
    pub fn announced(self) -> Self {
        Self {
            announced: true,
            ..self
        }
    }

    /// Whether a removal Shoal announces asked the stop.
    pub fn announces_removal(&self) -> bool {
        self.cause == EndCause::Removal && self.announced
    }

    /// Whether the stop is a removal whose removal record keeps the agents.
    pub fn keeps_removed_agents(&self) -> bool {
        self.save == Save::RemovedAgents
    }

    pub fn before_shutdown(&self) -> bool {
        self.save == Save::Shutdown
    }

    /// Whether the wrapper saves its agent's session, or its interrupted
    /// command when it runs no agent.
    pub fn saves(&self, agent: bool) -> bool {
        match self.save {
            Save::Nothing => false,
            Save::Everything | Save::Shutdown => true,
            Save::RemovedAgents => agent,
        }
    }
}
