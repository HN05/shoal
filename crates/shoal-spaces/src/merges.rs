//! A local merge of a workspace's branch: its merge and push. The daemon
//! records each step before the merge's worker takes it, so the merge goes
//! on from that step after a restart or the loss of its worker, once its
//! repository shows whether the step had its effect.
//! `docs/design/git.md` (Recorded merges) describes it.
pub(crate) mod decide;
mod facts;
mod finish;
pub(crate) mod operation;
mod owner;
pub(crate) mod record;
mod resume;
mod steps;

pub use operation::assign;
pub use record::{MergeRecord, PlannedMerge};

#[cfg(test)]
pub(crate) mod tests;
