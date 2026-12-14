use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{agent::Agent, config::modes::ModeName, launches::settling::ModeOption};

/// The open issue or PR a new thread starts on, by its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StartItem {
    Issue(u64),
    Pr(u64),
}

impl StartItem {
    /// How the item is named beside its title, such as `Issue #42`.
    pub fn label(self) -> String {
        match self {
            Self::Issue(number) => format!("Issue #{number}"),
            Self::Pr(number) => format!("PR #{number}"),
        }
    }
}

/// The item a draft's thread starts on, with the title it shows by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitledItem {
    pub item: StartItem,
    pub title: String,
}

/// What a new thread starts on: a repository, or one of its items, whose
/// labels may settle the thread's mode.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct StartOf {
    pub repository: RepositoryId,
    pub item: Option<StartItem>,
}

impl StartOf {
    pub fn repository(repository: RepositoryId) -> Self {
        Self {
            repository,
            item: None,
        }
    }
}

/// What the daemon offers a new thread to start with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartChoices {
    /// The modes that fit a new thread, the usual one first.
    pub modes: Vec<ModeOption>,
    /// The agents whose programs the shell's search path holds.
    pub installed: Vec<Agent>,
    /// The agent a start that names none runs.
    pub default_agent: Option<Agent>,
}

impl StartChoices {
    /// The mode a start takes: `picked` while the daemon offers it, else
    /// the usual one.
    pub fn mode(&self, picked: Option<&ModeName>) -> Option<&ModeOption> {
        let picked = picked.and_then(|picked| self.modes.iter().find(|mode| mode.name == *picked));
        picked.or_else(|| self.modes.first())
    }

    /// The agents a start may name: the installed ones, and the default
    /// where the shell's search path lacks it but the daemon's may hold it.
    pub fn agents(&self) -> Vec<&Agent> {
        let default = (self.default_agent.iter()).filter(|agent| !self.installed.contains(agent));
        self.installed.iter().chain(default).collect()
    }

    /// The agent a start runs: `picked` while it is offered, else the
    /// default, else the first installed one.
    pub fn agent(&self, picked: Option<&Agent>) -> Option<&Agent> {
        let offered = self.agents();
        let picked =
            picked.and_then(|picked| offered.iter().copied().find(|agent| *agent == picked));
        picked
            .or(self.default_agent.as_ref())
            .or_else(|| offered.first().copied())
    }
}

/// Whether a start in `mode` names a branch: its workspace opens on one.
/// A start whose mode the daemon has yet to name may, as before.
pub fn takes_branch(mode: Option<&ModeOption>) -> bool {
    mode.is_none_or(|mode| mode.worktree && mode.branch)
}

#[cfg(test)]
mod tests;
