//! `shoal pr open`'s push and PR opening, which runs as one operation: the
//! daemon records each step before its worker takes it, so the opening
//! resumes after a restart. `docs/design/links.md` (The recorded opening)
//! describes it.
pub(crate) mod decide;
mod finish;
mod live;
pub(crate) mod operation;
mod owner;
mod posted;
pub(crate) mod record;
mod resume;
mod start;
mod step;

pub(crate) use live::Active;
pub use record::{PostedPull, PullOpeningRecord};

#[cfg(test)]
pub(crate) mod tests;
