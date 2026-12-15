//! The daemon's answers to [`MachineMethod`] requests. Only the user sends
//! those that act on every space of a machine.
mod cleanup;

use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::space_names::SpaceSelector;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::{
    protocol::{Body, MachineMethod},
    refusal::{Reason, Refusal},
};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: MachineMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        MachineMethod::CleanMachine(request) => {
            Body::Cleanup(cleanup::run(manager, caller, *request).await?)
        }
        MachineMethod::SelectMachine(selector) => {
            Body::SelectedMachine(manager.hub.select_machine(&**manager, selector).await?)
        }
        MachineMethod::PauseMachine { machine } => {
            Body::MachinePaused(manager.pause(machine.as_deref()).await?)
        }
        MachineMethod::UnpauseMachine { machine } => {
            Body::MachineUnpaused(manager.unpause(machine.as_deref()).await?)
        }
        MachineMethod::CaffeinateMachine {
            machine,
            level,
            ends,
        } => Body::MachineCaffeinated(manager.caffeinate(machine.as_deref(), level, ends).await?),
        MachineMethod::ReadKeepAwake { machine } => {
            Body::KeepAwake(manager.keep_awake(machine.as_deref()).await?)
        }
        MachineMethod::ListSkills { machine } => {
            Body::Skills(manager.skill_listing(caller, machine.as_deref()).await?)
        }
        MachineMethod::ChangeSkill(change) => {
            Body::SkillChange(super::skills::change(manager, caller, change).await?)
        }
    }))
}

impl Checked for MachineMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::CleanMachine(_)
            | Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ReadKeepAwake { .. }
            | Self::ListSkills { .. }
            | Self::SelectMachine(_)
            | Self::ChangeSkill(_) => None,
        }
    }
}

impl Scoped for MachineMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        _caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        match users_only(self) {
            // What the user-wide skill directories and the skill sources
            // hold is no space's; the `skills` permission governs a change.
            None => Ok(None),
            Some(reason) => Err(Refusal::new(Reason::NotReady, reason).into()),
        }
    }

    fn need(&self) -> Need {
        match self {
            MachineMethod::SelectMachine(_)
            | MachineMethod::ReadKeepAwake { .. }
            | MachineMethod::ListSkills { .. } => Need::ReadControlled(Reading::Only),
            MachineMethod::CleanMachine(_)
            | MachineMethod::PauseMachine { .. }
            | MachineMethod::UnpauseMachine { .. }
            | MachineMethod::CaffeinateMachine { .. }
            | MachineMethod::ChangeSkill(_) => Need::Control,
        }
    }
}

/// Why only the user sends `method`; `None` when any caller may.
fn users_only(method: &MachineMethod) -> Option<&'static str> {
    let reason = match method {
        MachineMethod::PauseMachine { .. } | MachineMethod::UnpauseMachine { .. } => {
            "only the user pauses and unpauses a machine, since that acts on every space there"
        }
        MachineMethod::CaffeinateMachine { .. } | MachineMethod::ReadKeepAwake { .. } => {
            "only the user caffeinates a machine, since a laptop kept awake in a bag drains its battery and heats up"
        }
        MachineMethod::CleanMachine(_)
        | MachineMethod::SelectMachine(_)
        | MachineMethod::ListSkills { .. }
        | MachineMethod::ChangeSkill(_) => return None,
    };
    Some(reason)
}

#[cfg(test)]
mod tests;
