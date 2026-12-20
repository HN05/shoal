use std::path::PathBuf;

use shoal_protocol::executions::ExecutionKind;

#[derive(Clone)]
pub(super) enum Mode {
    Command,
    Recorded {
        shoal_run: bool,
        directory: Option<PathBuf>,
    },
    /// The command is kept for `shoal resume` as a recorded command is.
    Admitted {
        directory: Option<PathBuf>,
        admission: super::admission::Admission,
    },
    /// Takes the saved agents and commands of the executions it `restores` once
    /// it starts.
    Recovery {
        restores: Vec<shoal_ids::execution_ids::ExecutionId>,
        source: Option<shoal_protocol::launches::LaunchSource>,
    },
    /// No stdin, output appended to `log`, and the launch reported on stdout
    /// for the spawning CLI. An app that restores an agent takes the saved
    /// agents and commands of the executions it `restores` once it starts. An
    /// agent that speaks ACP runs with the wrapper as its client, which starts
    /// its session as `acp` says.
    Detached {
        log: PathBuf,
        job: bool,
        jobserver: Option<super::jobs::Jobs>,
        restores: Vec<shoal_ids::execution_ids::ExecutionId>,
        acp: Option<Box<super::acp::Opening>>,
    },
    Merge {
        options: crate::model::MergeOptions,
        result: PathBuf,
    },
    /// Output goes on stderr so stdout stays for the caller's result.
    Publish,
    /// In `worktree` when its space sets up a worktree it writes in place of
    /// its own.
    Setup {
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
    },
    /// Restarted whenever its command exits until it is stopped.
    Demo {
        launch: Box<shoal_protocol::demos::Launch>,
    },
}

impl Mode {
    pub(super) fn directory<'a>(&'a self, root: &'a std::path::Path) -> &'a std::path::Path {
        match self {
            Self::Recorded { directory, .. } | Self::Admitted { directory, .. } => {
                directory.as_deref().unwrap_or(root)
            }
            _ => root,
        }
    }

    /// A detached command or a demo never does.
    pub(super) fn in_callers_terminal(&self) -> bool {
        !matches!(self, Self::Detached { .. } | Self::Demo { .. })
    }

    pub(super) fn kind(&self) -> ExecutionKind {
        match self {
            Self::Command
            | Self::Recorded { .. }
            | Self::Admitted { .. }
            | Self::Recovery { .. }
            | Self::Detached { .. }
            | Self::Publish
            | Self::Demo { .. } => ExecutionKind::Command,
            Self::Merge { .. } => ExecutionKind::Merge,
            Self::Setup { .. } => ExecutionKind::Setup,
        }
    }

    pub(super) fn publishes(&self) -> bool {
        matches!(self, Self::Publish)
    }

    pub(super) fn is_setup(&self) -> bool {
        matches!(self, Mode::Setup { .. })
    }

    /// In place of the one its space works in.
    pub(super) fn worktree(&self) -> Option<&shoal_ids::worktree_ids::WorktreeId> {
        match self {
            Mode::Setup { worktree } => worktree.as_ref(),
            _ => None,
        }
    }

    /// Setup and merge depend on gates the daemon holds.
    pub(super) fn reattaches(&self) -> bool {
        self.kind() == ExecutionKind::Command
    }

    pub(super) fn admission(&self) -> Option<&super::admission::Admission> {
        match self {
            Self::Admitted { admission, .. } => Some(admission),
            _ => None,
        }
    }

    pub(super) fn shoal_run(&self) -> bool {
        matches!(
            self,
            Self::Recorded {
                shoal_run: true,
                ..
            } | Self::Admitted { .. }
        )
    }

    pub(super) fn records_stopped_command(&self) -> bool {
        matches!(self, Self::Recorded { .. } | Self::Admitted { .. })
    }

    pub(super) fn runs_job(&self) -> bool {
        matches!(self, Self::Detached { job: true, .. })
    }

    pub(super) fn job_jobserver(&self) -> Option<&super::jobs::Jobs> {
        match self {
            Self::Detached { jobserver, .. } => jobserver.as_ref(),
            _ => None,
        }
    }

    /// Inner runs would otherwise wait for the memory it holds.
    pub(super) fn counts_inner_runs(&self) -> bool {
        self.admission().is_some() || self.runs_job()
    }

    pub(super) fn own_push_gate(&self) -> OwnPushGate {
        match self {
            Self::Detached { job: true, .. } | Self::Demo { .. } => OwnPushGate::Always,
            Self::Command
            | Self::Recorded { .. }
            | Self::Admitted { .. }
            | Self::Detached { job: false, .. }
            | Self::Recovery { .. }
            | Self::Setup { .. } => OwnPushGate::WhenScoped,
            Self::Publish | Self::Merge { .. } => OwnPushGate::Never,
        }
    }

    pub(super) fn acp(&self) -> Option<&super::acp::Opening> {
        match self {
            Self::Detached { acp, .. } => acp.as_deref(),
            _ => None,
        }
    }

    pub(super) fn source(&self) -> Option<shoal_protocol::launches::LaunchSource> {
        match self {
            Self::Recovery { source, .. } => source.clone(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnPushGate {
    /// The daemon starts a CI job's and a demo's wrapper, which carries no
    /// starter's token.
    Always,
    /// The workspace's `[env]` could otherwise turn off the gate it inherited.
    /// The user's own commands push as the user.
    WhenScoped,
    /// Shoal authorized the pushes itself, as a publish's or a merge's.
    Never,
}
