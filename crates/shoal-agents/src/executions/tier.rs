use shoal_protocol::executions::{ExecutionKind, Tier};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Runs {
    pub kind: ExecutionKind,
    pub agent: bool,
    pub publish: bool,
}

impl Runs {
    /// Shoal's own Git operations run as they were started, an agent above the
    /// work it starts, and any other command, such as setup, a demo or a CI
    /// job, as that work.
    pub(crate) fn tier(self) -> Tier {
        match self.kind {
            ExecutionKind::Merge => Tier::Daemon,
            ExecutionKind::Command if self.publish => Tier::Daemon,
            ExecutionKind::Command if self.agent => Tier::Agent,
            ExecutionKind::Command | ExecutionKind::Setup => Tier::Work,
        }
    }
}

#[cfg(test)]
mod tests;
