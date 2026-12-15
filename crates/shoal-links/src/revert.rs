//! `shoal pr revert`'s revert of a merged PR, which runs as one operation
//! whether or not the forge reverts PRs: the daemon records each step
//! before its worker takes it, so the revert resumes after a restart.
//! `docs/design/forge.md` (Reverts) describes it.
pub(crate) mod decide;
mod finish;
mod forge;
pub(crate) mod operation;
pub(crate) mod record;
mod resume;
mod start;
mod step;

pub use record::RevertRecord;

#[cfg(test)]
pub(crate) mod tests;
