//! The daemon records each step before the preparation's worker takes it, so
//! the preparation goes on from that step after a restart or the loss of its
//! worker. `docs/design/spaces.md` (Recorded steps) describes it.
pub(crate) mod decide;
mod operation;
mod owner;
pub(crate) mod record;
mod resume;
mod steps;

pub use operation::{assign, creation_cancelled, under_way};
pub use record::PreparationRecord;

#[cfg(test)]
pub(crate) mod tests;
