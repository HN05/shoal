//! What kind of command a tracked execution runs, which decides its streams,
//! its daemon record and what happens when it stops.
use std::path::PathBuf;

use shoal_protocol::executions::ExecutionKind;

#[derive(Clone)]
pub(super) enum Mode {
    Command,
    Recorded {
        shoal_run: bool,
        directory: Option<PathBuf>,
    },
    /// A `shoal run` command that holds `admission` while it runs, kept
    /// for `shoal resume` as a recorded command is.
    Admitted {
        directory: Option<PathBuf>,
        admission: super::admission::Admission,
    },
    /// A restored agent session, which takes the saved agents and commands
    /// of the executions it `restores` once it starts. `source` says what
    /// made a restore the user runs here.
    Recovery {
        restores: Vec<shoal_ids::execution_ids::ExecutionId>,
        source: Option<shoal_protocol::launches::LaunchSource>,
    },
    /// A caller-chosen command without a terminal: no stdin, output appended
    /// to `log`, and the launch reported on stdout for the spawning CLI.
    /// `job` says it runs a CI job the daemon's runner claimed, whose steps
    /// reach `jobserver` where it runs under one. An app that
    /// restores an agent takes the saved agents and commands of the
    /// executions it `restores` once it starts. An agent that speaks ACP
    /// runs with the wrapper as its client, which starts its session as
    /// `acp` says.
    Detached {
        log: PathBuf,
        job: bool,
        jobserver: Option<super::jobs::Jobs>,
        restores: Vec<shoal_ids::execution_ids::ExecutionId>,
        acp: Option<Box<super::acp::Opening>>,
    },
    /// Merging, whose worker writes what it merged, or why it could not,
    /// to `result`; `options` say how it runs.
    Merge {
        options: crate::model::MergeOptions,
        result: PathBuf,
    },
    /// Unmerging, whose worker writes what it undid, or why it could not,
    /// to `result`.
    Unmerge {
        result: PathBuf,
    },
    /// A command publishing for the workspace under its agent account, with
    /// output on stderr so stdout stays for the caller's result.
    Publish,
    /// The repository's configured setup command, in `worktree` when its
    /// space sets up a worktree it writes in place of its own.
    Setup {
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
    },
    /// A demo, restarted whenever its command exits until it is stopped.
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

    /// Whether the command runs in the caller's terminal: a detached command
    /// or a demo never does.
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
            Self::Unmerge { .. } => ExecutionKind::Unmerge,
            Self::Setup { .. } => ExecutionKind::Setup,
        }
    }

    /// Whether its command pushes for the workspace, as Shoal's own Git
    /// operation.
    pub(super) fn publishes(&self) -> bool {
        matches!(self, Self::Publish)
    }

    pub(super) fn is_setup(&self) -> bool {
        matches!(self, Mode::Setup { .. })
    }

    /// The worktree it runs in, in place of the one its space works in.
    pub(super) fn worktree(&self) -> Option<&shoal_ids::worktree_ids::WorktreeId> {
        match self {
            Mode::Setup { worktree } => worktree.as_ref(),
            _ => None,
        }
    }

    /// Commands keep running across a daemon restart; setup, merge and
    /// unmerge depend on gates the daemon holds.
    pub(super) fn reattaches(&self) -> bool {
        self.kind() == ExecutionKind::Command
    }

    /// The admission of the `shoal run` command this mode runs.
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

    /// Whether `shoal resume` reports its command once `shoal stop`
    /// interrupts it.
    pub(super) fn records_stopped_command(&self) -> bool {
        matches!(self, Self::Recorded { .. } | Self::Admitted { .. })
    }

    /// Whether it runs a CI job the daemon's runner claimed.
    pub(super) fn runs_job(&self) -> bool {
        matches!(self, Self::Detached { job: true, .. })
    }

    /// The jobserver of the CI job it runs, where the job runs under one.
    pub(super) fn job_jobserver(&self) -> Option<&super::jobs::Jobs> {
        match self {
            Self::Detached { jobserver, .. } => jobserver.as_ref(),
            _ => None,
        }
    }

    /// Whether its own admission counts the `shoal run` commands inside it,
    /// which would otherwise wait for the memory it holds: a `shoal run`
    /// command's, or a CI job's, which the daemon admitted.
    pub(super) fn counts_inner_runs(&self) -> bool {
        self.admission().is_some() || self.runs_job()
    }

    /// When its launch without an agent holds the child's pushes to the
    /// workspace's own `push` permission.
    pub(super) fn own_push_gate(&self) -> OwnPushGate {
        match self {
            Self::Detached { job: true, .. } | Self::Demo { .. } => OwnPushGate::Always,
            Self::Command
            | Self::Recorded { .. }
            | Self::Admitted { .. }
            | Self::Detached { job: false, .. }
            | Self::Recovery { .. }
            | Self::Setup { .. } => OwnPushGate::WhenScoped,
            Self::Publish | Self::Merge { .. } | Self::Unmerge { .. } => OwnPushGate::Never,
        }
    }

    /// How the wrapper starts the session of the agent it serves as ACP
    /// client, when it does.
    pub(super) fn acp(&self) -> Option<&super::acp::Opening> {
        match self {
            Self::Detached { acp, .. } => acp.as_deref(),
            _ => None,
        }
    }

    /// What made the restore this mode runs, if it says.
    pub(super) fn source(&self) -> Option<shoal_protocol::launches::LaunchSource> {
        match self {
            Self::Recovery { source, .. } => source.clone(),
            _ => None,
        }
    }
}

/// When a launch without an agent holds its child's pushes to its
/// workspace's own `push` permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnPushGate {
    /// Whoever started it: the daemon starts a CI job's and a demo's
    /// wrapper, which carries no starter's token.
    Always,
    /// When a process that acts as a space started it, such as an agent's
    /// or a job step's `shoal run` or `shoal setup`, whose workspace's
    /// `[env]` could otherwise turn off the gate it inherited. The user's
    /// own commands push as the user.
    WhenScoped,
    /// Shoal authorized its pushes itself, as a publish's or a merge's.
    Never,
}
