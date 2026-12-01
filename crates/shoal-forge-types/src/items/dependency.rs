//! An issue's "blocked by" dependencies, as a forge records them.
use crate::items::reference::ItemRef;

/// An item the forge records as blocking an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub blocker: ItemRef,
    pub open: bool,
    /// The forge's ID for the record, which removing it takes where the
    /// blocker's reference is not enough: GitHub's ID of the blocking issue,
    /// GitLab's ID of the link.
    pub id: Option<u64>,
}
