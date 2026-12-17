//! A workspace's preparation: its worktree, setup, PR link, post-setup hook
//! and queued agent. The daemon records each step before the preparation's
//! worker takes it, so the preparation resumes after a restart.
//! `docs/design/spaces.md` (Recorded steps) describes it.
pub(crate) mod decide;
pub(crate) mod record;

pub use record::PreparationRecord;

#[cfg(test)]
pub(crate) mod tests;
