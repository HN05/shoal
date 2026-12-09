use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::Selector;

use super::{Forwarding, Target, operations::OperationKind};
use crate::space_names::SpaceName;
use crate::state::WorkspaceState;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

/// Daemon administration, which must reach a daemon of any release.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DaemonMethod {
    Status,
    ReloadConfig,
    /// The slow record of the joined machine `machine` names, or of this
    /// one, newest first, as far as the caller's scope reaches. Answers
    /// with [`super::Body::SlowUnits`].
    SlowUnits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<crate::time::UnixTime>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<String>,
    },
    /// The entries of this machine's change log that the query returns,
    /// for the user alone. Answers with [`super::Body::ChangeLogEntries`].
    ChangeLog(crate::change_log::EntryQuery),
    /// Every record this machine's store holds in memory, at the log's
    /// last entry whose change it holds, for the user alone. Answers with
    /// [`super::Body::ChangeLogRecords`].
    ChangeLogRecords,
}

/// Ask the daemon to exit. Daemons answer it before their protocol check, so
/// service commands reach a daemon of another release; keep its spelling.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct ExitRequest {
    pub exit: Exit,
    #[serde(default)]
    pub when: ExitWhen,
}

/// When the daemon exits, against work in progress that its exit would cut
/// off. A daemon that waits sends the work it waits for as
/// [`super::Body::ExitWaits`], again each time it changes, before `ok`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitWhen {
    /// At once, whatever runs.
    #[default]
    Now,
    /// Once that work has ended, holding back new work meanwhile.
    Idle,
    /// At once when no such work runs; otherwise not at all, after sending
    /// the work that runs.
    IfIdle,
}

/// Work in progress that the daemon's exit would cut off. Agents and CI
/// jobs reattach to the next daemon, so none of them is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Work {
    /// A workspace in a state its exit would interrupt, such as preparing
    /// or removing.
    Workspace {
        workspace: WorkPlace,
        state: WorkspaceState,
    },
    /// An operation's worker, such as a PR's push or a merge.
    Operation {
        workspace: WorkPlace,
        operation: OperationKind,
    },
    /// A command in the workspace whose wrapper stops with the daemon, such
    /// as `shoal setup`.
    Command { workspace: WorkPlace },
    /// Requests and background passes, such as a cleanup sweep or a sync of
    /// a checkout, when nothing else runs.
    Other,
}

impl Work {
    /// Whether `work` refuses an exit that waits only when nothing but
    /// requests and background passes runs, which end soon on their own.
    pub fn refuses_idle_exit(work: &[Self]) -> bool {
        work.iter().any(Self::refuses_idle)
    }

    fn refuses_idle(&self) -> bool {
        match self {
            Self::Other => false,
            Self::Workspace { .. } | Self::Operation { .. } | Self::Command { .. } => true,
        }
    }

    /// Add each piece of `work` to `listed` that it does not list yet.
    pub fn list_new(listed: &mut Vec<Self>, work: impl IntoIterator<Item = Self>) {
        for work in work {
            if !listed.contains(&work) {
                listed.push(work);
            }
        }
    }

    /// Each piece of `work` named, as `3 api (removing), 5 docs (merging)`.
    pub fn names(work: &[Self]) -> String {
        let names: Vec<_> = work.iter().map(Self::name).collect();
        names.join(", ")
    }

    fn name(&self) -> String {
        match self {
            Self::Workspace { workspace, state } => workspace.doing(state.as_str()),
            Self::Operation {
                workspace,
                operation,
            } => workspace.doing(operation.doing()),
            Self::Command { workspace } => workspace.doing("running a command"),
            Self::Other => "requests and background tasks".into(),
        }
    }
}

/// The workspace a piece of [`Work`] works in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkPlace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
}

impl WorkPlace {
    fn doing(&self, doing: &str) -> String {
        let selector = Selector::from(self.number);
        format!("{selector} {} ({doing})", self.name)
    }
}

/// What happens to running work as the daemon exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    /// Work stops as `shoal stop --all` stops it.
    Stop,
    /// Work keeps running and reattaches to the next daemon.
    Restart,
}

/// What a daemon an exit request ended left, which it sends after its
/// answer to the request once its work has ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exited {
    /// The exit stopped work that waits for `shoal resume`, or may have
    /// where `spaces` names none.
    pub stopped_work: bool,
    /// The spaces of that work, by number; none from a daemon that cannot
    /// say whose, as one of an earlier release cannot.
    #[serde(default)]
    pub spaces: Vec<SpaceNumber>,
}

impl Exited {
    /// The spaces whose work the exit stopped and left for `shoal resume`;
    /// `None` when the daemon left stopped work without naming its spaces.
    pub fn stopped_spaces(self) -> Option<Vec<SpaceNumber>> {
        match self.stopped_work && self.spaces.is_empty() {
            true => None,
            false => Some(self.spaces),
        }
    }
}

impl DaemonMethod {
    /// Whether it administers the daemon, which reaches a daemon of any
    /// release, rather than reading what it recorded.
    pub(super) fn controls_daemon(&self) -> bool {
        match self {
            Self::Status | Self::ReloadConfig => true,
            Self::SlowUnits { .. } | Self::ChangeLog(_) | Self::ChangeLogRecords => false,
        }
    }

    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::Status | Self::SlowUnits { .. } | Self::ChangeLog(_) | Self::ChangeLogRecords => {
                true
            }
            Self::ReloadConfig => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::Status
            | Self::SlowUnits { .. }
            | Self::ReloadConfig
            | Self::ChangeLog(_)
            | Self::ChangeLogRecords => true,
        }
    }
}

impl DaemonMethod {
    /// Administration is about the caller's machine's daemon, and so is
    /// its change log. The slow record of the machine `--machine` names is
    /// read there, through the hub, while it is online.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Status | Self::ReloadConfig | Self::ChangeLog(_) | Self::ChangeLogRecords => {
                Forwarding::Never
            }
            Self::SlowUnits { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Status
            | Self::ReloadConfig
            | Self::SlowUnits { .. }
            | Self::ChangeLog(_)
            | Self::ChangeLogRecords => None,
        }
    }
}
