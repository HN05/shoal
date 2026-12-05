use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};

/// Requests about a machine as a whole: this one, or the other joined
/// machine they name by its name or ID, which the daemon asks through the
/// hub.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MachineMethod {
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
    /// earlier caffeine, `until` then, or until the machine next wakes.
    /// Answers, once the machine applied it, with
    /// [`super::Body::MachineCaffeinated`].
    CaffeinateMachine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
        level: crate::keep_awake::KeepAwake,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<crate::time::UnixTime>,
    },
    /// The machine's `keep_awake` level and its caffeine. Answers with
    /// [`super::Body::KeepAwake`].
    ReadKeepAwake {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// This machine's content sources and the skills in its AI tools'
    /// skill directories. Answers with [`super::Body::Skills`].
    ListSkills,
}

impl MachineMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. } => false,
            Self::ReadKeepAwake { .. } | Self::ListSkills => true,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ReadKeepAwake { .. } | Self::ListSkills => true,
            Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. } => false,
        }
    }
}

impl MachineMethod {
    /// Each acts on a machine, not a space. The machine `--machine` names
    /// answers through the hub while it is online; skills are listed only
    /// for the caller's own machine.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ReadKeepAwake { .. } => Forwarding::Online,
            Self::ListSkills => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::PauseMachine { .. }
            | Self::UnpauseMachine { .. }
            | Self::CaffeinateMachine { .. }
            | Self::ReadKeepAwake { .. }
            | Self::ListSkills => None,
        }
    }
}
