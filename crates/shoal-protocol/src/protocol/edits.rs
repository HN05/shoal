use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::{
    edits::{EditNumber, ToolEdit},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditMethod {
    /// What a tool call of the caller's agent changed in its space's
    /// worktree, from the agent's hook; what the agent is told about it.
    RecordEdit {
        edit: ToolEdit,
    },
    /// The first of the absolute `paths` an edit tool of the caller's agent
    /// may not write, as its hook asks before the tool runs.
    CheckWrites {
        paths: Vec<std::path::PathBuf>,
    },
    ListEdits {
        filter: EditFilter,
    },
    EditDiffs {
        filter: EditFilter,
    },
    ClaimEdits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<EditNumber>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadNumber>,
    },
    /// The user edited or saved the files `paths`, by absolute path, as
    /// an editor reports them, which makes an edit an agent's command
    /// made to one while it ran mixed.
    ReportEdits {
        paths: Vec<std::path::PathBuf>,
    },
    UnclaimEdits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<EditNumber>,
    },
}

impl EditMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CheckWrites { .. } | Self::ListEdits { .. } | Self::EditDiffs { .. } => true,
            Self::RecordEdit { .. }
            | Self::ClaimEdits { .. }
            | Self::ReportEdits { .. }
            | Self::UnclaimEdits { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckWrites { .. } | Self::ListEdits { .. } | Self::EditDiffs { .. } => true,
            Self::RecordEdit { .. }
            | Self::ClaimEdits { .. }
            | Self::ReportEdits { .. }
            | Self::UnclaimEdits { .. } => false,
        }
    }
}

impl EditMethod {
    /// A hook records its own agent's edits where it runs; the others go
    /// to the machine of the space whose worktree the edits are in.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::RecordEdit { .. } | Self::CheckWrites { .. } | Self::ReportEdits { .. } => {
                Forwarding::Never
            }
            Self::ListEdits { .. }
            | Self::EditDiffs { .. }
            | Self::ClaimEdits { .. }
            | Self::UnclaimEdits { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::RecordEdit { .. } | Self::CheckWrites { .. } | Self::ReportEdits { .. } => None,
            Self::ListEdits { filter } | Self::EditDiffs { filter } => filter.target(),
            Self::ClaimEdits { space, .. } | Self::UnclaimEdits { space, .. } => {
                space.as_ref().map(Target::Space)
            }
        }
    }
}

impl EditFilter {
    fn target(&self) -> Option<Target<'_>> {
        match self.thread.as_ref().and_then(ThreadNumber::full) {
            Some(thread) => Some(Target::Item(thread)),
            None => self.space.as_ref().map(Target::Space),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct EditFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadNumber>,
    /// The number of one of the thread's posts, counted from 1 as a
    /// thread shows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u32>,
}
