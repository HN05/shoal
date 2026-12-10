use crate::{Filter, Filters, Kind};

/// A step from an entity to a set of another kind, which a selector spells
/// as the owner, `/` and the kind: `m1/s`, `i42/s`. `docs/design/cli.md`
/// states what each one holds. A step "via spaces" holds what the spaces
/// of the first step hold: `m1/pr` is the PRs the spaces on machine 1 link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Relation {
    /// A space's children.
    Children,
    SpaceMachine,
    SpaceRepository,
    /// The PRs, issues and CI runs a space links.
    SpacePrs,
    SpaceIssues,
    SpaceRuns,
    /// The threads and approval requests a space numbers.
    SpaceThreads,
    SpaceApprovals,
    /// The alerts a space sent or received.
    SpaceAlerts,
    MachineSpaces,
    /// The repositories registered on a machine.
    MachineRepositories,
    /// Via the machine's spaces.
    MachinePrs,
    MachineIssues,
    MachineRuns,
    MachineThreads,
    MachineAlerts,
    RepositorySpaces,
    /// The machines a repository is registered on.
    RepositoryMachines,
    /// A repository's PRs, issues and CI runs on its forge.
    RepositoryPrs,
    RepositoryIssues,
    RepositoryRuns,
    /// Via the repository's spaces.
    RepositoryThreads,
    RepositoryAlerts,
    /// The spaces working an issue.
    IssueSpaces,
    /// Via the issue's spaces.
    IssueMachines,
    IssueRepository,
    /// The PRs that close an issue.
    ClosingPrs,
    SubIssues,
    /// The alerts an issue's comments caused.
    IssueAlerts,
    /// The space owning a PR's branch.
    PrSpaces,
    /// Via that space.
    PrMachines,
    PrRepository,
    /// The PRs stacked on a PR.
    StackedPrs,
    /// The issues a PR closes.
    ClosedIssues,
    PrRuns,
    ReviewThreads,
    /// The alerts a PR's comments, checks and reviews caused.
    PrAlerts,
    /// The space owning a CI run's branch.
    RunSpaces,
    /// The machines that ran a CI run's jobs with Shoal's runner.
    RunMachines,
    RunRepository,
    RunPr,
    RunAlerts,
    /// The spaces numbering a thread.
    ThreadSpaces,
    /// The alerts a thread caused.
    ThreadAlerts,
    /// An alert's sender and recipients.
    AlertSpaces,
}

impl Relation {
    pub const ALL: [Self; 45] = [
        Self::Children,
        Self::SpaceMachine,
        Self::SpaceRepository,
        Self::SpacePrs,
        Self::SpaceIssues,
        Self::SpaceRuns,
        Self::SpaceThreads,
        Self::SpaceApprovals,
        Self::SpaceAlerts,
        Self::MachineSpaces,
        Self::MachineRepositories,
        Self::MachinePrs,
        Self::MachineIssues,
        Self::MachineRuns,
        Self::MachineThreads,
        Self::MachineAlerts,
        Self::RepositorySpaces,
        Self::RepositoryMachines,
        Self::RepositoryPrs,
        Self::RepositoryIssues,
        Self::RepositoryRuns,
        Self::RepositoryThreads,
        Self::RepositoryAlerts,
        Self::IssueSpaces,
        Self::IssueMachines,
        Self::IssueRepository,
        Self::ClosingPrs,
        Self::SubIssues,
        Self::IssueAlerts,
        Self::PrSpaces,
        Self::PrMachines,
        Self::PrRepository,
        Self::StackedPrs,
        Self::ClosedIssues,
        Self::PrRuns,
        Self::ReviewThreads,
        Self::PrAlerts,
        Self::RunSpaces,
        Self::RunMachines,
        Self::RunRepository,
        Self::RunPr,
        Self::RunAlerts,
        Self::ThreadSpaces,
        Self::ThreadAlerts,
        Self::AlertSpaces,
    ];

    /// The kind it steps from and the kind of the set it reaches.
    pub const fn step(self) -> (Kind, Kind) {
        use Kind::*;
        match self {
            Self::Children => (Space, Space),
            Self::SpaceMachine => (Space, Machine),
            Self::SpaceRepository => (Space, Repository),
            Self::SpacePrs => (Space, Pr),
            Self::SpaceIssues => (Space, Issue),
            Self::SpaceRuns => (Space, Ci),
            Self::SpaceThreads => (Space, Thread),
            Self::SpaceApprovals => (Space, Approval),
            Self::SpaceAlerts => (Space, Alert),
            Self::MachineSpaces => (Machine, Space),
            Self::MachineRepositories => (Machine, Repository),
            Self::MachinePrs => (Machine, Pr),
            Self::MachineIssues => (Machine, Issue),
            Self::MachineRuns => (Machine, Ci),
            Self::MachineThreads => (Machine, Thread),
            Self::MachineAlerts => (Machine, Alert),
            Self::RepositorySpaces => (Repository, Space),
            Self::RepositoryMachines => (Repository, Machine),
            Self::RepositoryPrs => (Repository, Pr),
            Self::RepositoryIssues => (Repository, Issue),
            Self::RepositoryRuns => (Repository, Ci),
            Self::RepositoryThreads => (Repository, Thread),
            Self::RepositoryAlerts => (Repository, Alert),
            Self::IssueSpaces => (Issue, Space),
            Self::IssueMachines => (Issue, Machine),
            Self::IssueRepository => (Issue, Repository),
            Self::ClosingPrs => (Issue, Pr),
            Self::SubIssues => (Issue, Issue),
            Self::IssueAlerts => (Issue, Alert),
            Self::PrSpaces => (Pr, Space),
            Self::PrMachines => (Pr, Machine),
            Self::PrRepository => (Pr, Repository),
            Self::StackedPrs => (Pr, Pr),
            Self::ClosedIssues => (Pr, Issue),
            Self::PrRuns => (Pr, Ci),
            Self::ReviewThreads => (Pr, Thread),
            Self::PrAlerts => (Pr, Alert),
            Self::RunSpaces => (Ci, Space),
            Self::RunMachines => (Ci, Machine),
            Self::RunRepository => (Ci, Repository),
            Self::RunPr => (Ci, Pr),
            Self::RunAlerts => (Ci, Alert),
            Self::ThreadSpaces => (Thread, Space),
            Self::ThreadAlerts => (Thread, Alert),
            Self::AlertSpaces => (Alert, Space),
        }
    }

    /// The relation from `from` to a set of `to`; none where no step leads.
    pub fn between(from: Kind, to: Kind) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|relation| relation.step() == (from, to))
    }

    /// The filters a set it reaches has unless the selector gives its own:
    /// `r12/pr` is `r12/pr:open`.
    pub fn default_filters(self) -> Option<Filters> {
        match self {
            Self::RepositoryPrs | Self::RepositoryIssues => Some(Filters::any(&[Filter::Open])),
            Self::RepositoryRuns => Some(Filters::any(&[Filter::Queued, Filter::Running])),
            _ => None,
        }
    }
}

impl Kind {
    /// The kinds a step from this kind reaches, in the order a refusal
    /// lists them.
    pub fn steps(self) -> Vec<Self> {
        (Relation::ALL.into_iter())
            .filter(|relation| relation.step().0 == self)
            .map(|relation| relation.step().1)
            .collect()
    }
}

#[cfg(test)]
mod tests;
