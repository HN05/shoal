use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MachineMethod {
    CleanMachine(Box<crate::cleanup::machine::Request>),
    SelectMachine(crate::hub::MachineSelector),
    /// Pause the machine: it admits no new work and hands what it has over,
    /// until unpaused. Answers with [`super::Body::MachinePaused`].
    PauseMachine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// Unpause the machine, which admits work again. Answers with
    /// [`super::Body::MachineUnpaused`].
    UnpauseMachine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// Put `level` in effect as the machine's `keep_awake`, in place of an
    /// earlier caffeine, until it `ends`.
    /// Answers, once the machine applied it, with
    /// [`super::Body::MachineCaffeinated`].
    CaffeinateMachine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
        level: crate::keep_awake::KeepAwake,
        ends: crate::caffeine::CaffeineEnd,
    },
    /// The machine's `keep_awake` level and its caffeine. Answers with
    /// [`super::Body::KeepAwake`].
    ReadKeepAwake {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// The machine's content sources and the skills in its AI tools'
    /// skill directories. Answers with [`super::Body::Skills`].
    ListSkills {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// Add a skill to a skill source, or remove one, as the caller's
    /// `skills` permission allows. Answers with
    /// [`super::Body::SkillChange`].
    ChangeSkill(crate::skills::SkillChange),
}

impl MachineMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CleanMachine(_)
            | Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ChangeSkill(_) => false,
            Self::SelectMachine(_) | Self::ReadKeepAwake { .. } | Self::ListSkills { .. } => true,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CleanMachine(request) => request.confirmed.is_none(),
            Self::SelectMachine(_) | Self::ReadKeepAwake { .. } | Self::ListSkills { .. } => true,
            Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ChangeSkill(_) => false,
        }
    }
}

impl MachineMethod {
    /// Each acts on a machine, not a space. The machine `--machine` names
    /// answers through the hub while it is online.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::CleanMachine(request) if request.machine.is_some() || request.requester != 0 => {
                Forwarding::Never
            }
            Self::CleanMachine(_)
            | Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ReadKeepAwake { .. }
            | Self::ListSkills { .. } => Forwarding::Online,
            Self::SelectMachine(_) | Self::ChangeSkill(_) => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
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
