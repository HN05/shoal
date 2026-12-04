use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::{
    edits::{EditNumber, ToolEdit},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

/// Requests about the edits Shoal records of agents' worktrees.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditMethod {
    /// What a tool call of the caller's agent changed in its space's
    /// worktree, from the agent's hook; the mixed edits it recorded.
    RecordEdit { edit: ToolEdit },
    /// The edits `filter` keeps, in the order they were made.
    ListEdits { filter: EditFilter },
    /// The edits `filter` keeps with the lines each removed and added.
    EditDiffs { filter: EditFilter },
    /// The edits `edits` names are its agent's, and with `thread`,
    /// for that thread.
    ClaimEdits {
        /// The space whose numbers bare ones name, the caller's own by
        /// default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<EditNumber>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadNumber>,
    },
    /// The user edited or saved the files `paths`, by absolute path, as
    /// an editor reports them, which makes an edit an agent's command
    /// made to one while it ran mixed.
    ReportEdits { paths: Vec<std::path::PathBuf> },
    /// The edits `edits` names are not its agent's, and for no thread.
    UnclaimEdits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        edits: Vec<EditNumber>,
    },
}

impl EditMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListEdits { .. } | Self::EditDiffs { .. } => true,
            Self::RecordEdit { .. }
            | Self::ClaimEdits { .. }
            | Self::ReportEdits { .. }
            | Self::UnclaimEdits { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListEdits { .. } | Self::EditDiffs { .. } => true,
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
            Self::RecordEdit { .. } | Self::ReportEdits { .. } => Forwarding::Never,
            Self::ListEdits { .. }
            | Self::EditDiffs { .. }
            | Self::ClaimEdits { .. }
            | Self::UnclaimEdits { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::RecordEdit { .. } | Self::ReportEdits { .. } => None,
            Self::ListEdits { filter } | Self::EditDiffs { filter } => filter.target(),
            Self::ClaimEdits { space, .. } | Self::UnclaimEdits { space, .. } => {
                space.as_ref().map(Target::Space)
            }
        }
    }
}

impl EditFilter {
    /// What a reading acts on: the thread it names, else the space.
    fn target(&self) -> Option<Target<'_>> {
        match self.thread.as_ref().and_then(ThreadNumber::full) {
            Some(thread) => Some(Target::Item(thread)),
            None => self.space.as_ref().map(Target::Space),
        }
    }
}

/// Which edits a reading returns: a thread's, those made since one of
/// its posts with `since`, else a space's latest.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct EditFilter {
    /// The space whose edits to read, the caller's own by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadNumber>,
    /// The number of one of the thread's posts, counted from 1 as a
    /// thread shows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u32>,
}
