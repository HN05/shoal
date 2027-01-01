use shoal_protocol::model::{ExecutionPlan, MergePlan};

#[derive(Debug, PartialEq)]
pub enum RecordChange {
    Merge(Box<MergePlan>),
}

impl RecordChange {
    pub fn of(plan: &ExecutionPlan) -> Option<Self> {
        plan.merge.clone().map(Self::Merge)
    }
}
