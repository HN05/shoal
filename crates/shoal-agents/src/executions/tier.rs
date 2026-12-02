//! Which tier an execution's command runs in.
use shoal_protocol::executions::{ExecutionKind, Tier};

/// What an execution runs, which decides its tier.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Runs {
    pub kind: ExecutionKind,
    /// It runs a tracked agent.
    pub agent: bool,
    /// It pushes for the workspace, as Shoal's own Git operation.
    pub publish: bool,
}

impl Runs {
    /// The tier its command runs in: Shoal's own Git operations run as they
    /// were started, an agent above the work it starts, and any other
    /// command, such as setup, a demo or a CI job, as that work.
    pub(crate) fn tier(self) -> Tier {
        match self.kind {
            ExecutionKind::Merge | ExecutionKind::Unmerge => Tier::Daemon,
            ExecutionKind::Command if self.publish => Tier::Daemon,
            ExecutionKind::Command if self.agent => Tier::Agent,
            ExecutionKind::Command | ExecutionKind::Setup => Tier::Work,
        }
    }
}

#[cfg(test)]
mod tests;
