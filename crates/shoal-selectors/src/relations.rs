use crate::{Filter, Filters, Kind};

/// A step "via spaces" holds what the spaces of the first step hold: `m1/pr` is the PRs the spaces on machine 1 link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Relation {
    Children,
    SpaceMachine,
    SpaceRepository,
    SpacePrs,
    SpaceIssues,
    SpaceRuns,
    SpaceThreads,
    SpaceApprovals,
    SpaceAlerts,
    MachineSpaces,
    MachineRepositories,
    MachinePrs,
    MachineIssues,
    MachineRuns,
    MachineThreads,
    MachineAlerts,
    RepositorySpaces,
    RepositoryMachines,
    RepositoryPrs,
    RepositoryIssues,
    RepositoryRuns,
    RepositoryThreads,
    RepositoryAlerts,
    IssueSpaces,
    IssueMachines,
    IssueRepository,
    ClosingPrs,
    SubIssues,
    IssueAlerts,
    PrSpaces,
    PrMachines,
    PrRepository,
    StackedPrs,
    ClosedIssues,
    PrRuns,
    ReviewThreads,
    PrAlerts,
    RunSpaces,
    RunMachines,
    RunRepository,
    RunPr,
    RunAlerts,
    ThreadSpaces,
    ThreadAlerts,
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

    pub fn between(from: Kind, to: Kind) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|relation| relation.step() == (from, to))
    }

    /// Whether Shoal keeps records of the step's members, without which
    /// the step is refused whatever the entity.
    pub const fn recorded(self) -> bool {
        !matches!(
            self,
            Self::ClosingPrs
                | Self::ClosedIssues
                | Self::ReviewThreads
                | Self::RunMachines
                | Self::RepositoryAlerts
                | Self::IssueAlerts
                | Self::PrAlerts
                | Self::RunAlerts
                | Self::ThreadAlerts
        )
    }

    pub fn default_filters(self) -> Option<Filters> {
        match self {
            Self::RepositoryPrs | Self::RepositoryIssues => Some(Filters::any(&[Filter::Open])),
            Self::RepositoryRuns => Some(Filters::any(&[Filter::Queued, Filter::Running])),
            _ => None,
        }
    }
}

impl Kind {
    /// The relation to an entity's children in its kind's hierarchy, which
    /// `//` follows down and `..` up; none for a kind without one.
    pub const fn children(self) -> Option<Relation> {
        match self {
            Self::Space => Some(Relation::Children),
            Self::Issue => Some(Relation::SubIssues),
            Self::Pr => Some(Relation::StackedPrs),
            _ => None,
        }
    }

    /// The kinds a step from it leads to, but those whose records Shoal
    /// does not keep yet.
    pub fn steps(self) -> Vec<Self> {
        (Relation::ALL.into_iter())
            .filter(|relation| relation.step().0 == self && relation.recorded())
            .map(|relation| relation.step().1)
            .collect()
    }

    /// What may follow a `/` after its entities to step from them, each
    /// with the kind it leads to: each step's prefix, `/k` down a
    /// hierarchy, and `..` up its own.
    pub fn onward(self) -> Vec<(String, Self)> {
        let mut onward = Vec::new();
        for step in self.steps() {
            onward.push((step.prefix().to_owned(), step));
            if step.children().is_some() {
                onward.push((format!("/{}", step.prefix()), step));
            }
        }
        if self.children().is_some() {
            onward.push(("..".to_owned(), self));
        }
        onward
    }

    /// Whether a step leads to it, so its prefix alone names a set.
    pub fn forms_sets(self) -> bool {
        (Relation::ALL.into_iter()).any(|relation| relation.step().1 == self)
    }
}

#[cfg(test)]
mod tests;
