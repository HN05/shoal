//! The change to the merge records an execution makes once it ends.
use shoal_protocol::model::{ExecutionPlan, MergePlan};

/// The change to the merge records an execution makes once it ends.
#[derive(Debug, PartialEq)]
pub enum RecordChange {
    Merge(Box<MergePlan>),
}

impl RecordChange {
    /// The change `plan`'s execution makes, if it merges.
    pub fn of(plan: &ExecutionPlan) -> Option<Self> {
        plan.merge.clone().map(Self::Merge)
    }
}
