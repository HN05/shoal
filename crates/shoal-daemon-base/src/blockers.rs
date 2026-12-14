//! What a lookup of the forge items and runs that block launches and spaces
//! found, by blocker.
use std::collections::HashMap;

use shoal_protocol::state::BlockerKind;

/// A blocker by its kind and target: a space's ID or an item's URL.
pub type Target = (BlockerKind, String);

#[derive(Clone, Default)]
pub struct WorkerBlockers {
    pub named: Vec<shoal_protocol::progress::Blocker>,
    pub assignments: Vec<Vec<shoal_protocol::progress::Blocker>>,
}

impl From<Vec<shoal_protocol::progress::Blocker>> for WorkerBlockers {
    fn from(named: Vec<shoal_protocol::progress::Blocker>) -> Self {
        Self {
            named,
            assignments: Vec::new(),
        }
    }
}

impl WorkerBlockers {
    pub fn is_empty(&self) -> bool {
        self.named.is_empty() && self.assignments.is_empty()
    }

    pub fn assignment_targets(&self) -> Vec<Vec<String>> {
        self.assignments
            .iter()
            .map(|group| group.iter().map(ToString::to_string).collect())
            .collect()
    }

    pub fn all(self) -> Vec<shoal_protocol::progress::Blocker> {
        let mut targets = self.named;
        for blocker in self.assignments.into_iter().flatten() {
            if !targets.contains(&blocker) {
                targets.push(blocker);
            }
        }
        targets
    }
}

/// What a lookup of a blocker found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// It cleared, as this says, such as `run <url> passed on main at <commit>`.
    Cleared(String),
    Open,
    /// The lookup failed, which keeps it.
    Failed(String),
}

/// What the forge says of each blocker it was asked about.
pub type Lookups = HashMap<Target, Lookup>;

/// Whether a waiting launch's blockers let it start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    /// It may start.
    Ready,
    /// What still blocks it, by name or URL.
    Waiting(Vec<String>),
}

/// A change of an issue's own blockers, with each item resolved: the issue,
/// the issues and PRs it gains and loses, the account that changes it, and
/// the space that changes it, whose own edit the change is; none for the
/// user's own.
pub struct IssueBlockerEdit {
    pub space: Option<shoal_ids::space_ids::SpaceId>,
    pub issue: shoal_forge_types::items::reference::ItemRef,
    pub account: shoal_forge::transport::account::Account,
    pub add: Vec<shoal_forge_types::items::reference::ItemRef>,
    pub remove: Vec<shoal_forge_types::items::reference::ItemRef>,
}

#[derive(Default)]
pub struct ChangedBlockers {
    pub blockers: Vec<shoal_forge_types::items::dependency::IssueBlocker>,
    pub failure: Option<anyhow::Error>,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct LaunchWaits {
    pub targets: Vec<Target>,
    pub assignments: Vec<Vec<String>>,
}

impl LaunchWaits {
    pub fn automatic(&self, url: &str) -> bool {
        self.assignments.iter().flatten().any(|item| item == url)
    }

    pub fn without(&self, removed: &[Target]) -> Self {
        let mut targets = self.targets.clone();
        targets.retain(|target| !removed.contains(target));
        let mut assignments = self.assignments.clone();
        for group in &mut assignments {
            group.retain(|url| targets.iter().any(|(_, target)| target == url));
        }
        if assignments.iter().any(Vec::is_empty) {
            targets.retain(|(_, target)| !self.automatic(target));
            assignments.clear();
        }
        Self {
            targets,
            assignments,
        }
    }
}
