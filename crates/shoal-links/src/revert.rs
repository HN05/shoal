//! The daemon records each revert step before the worker takes it.
//! See `docs/design/forge.md` for recovery after worker loss or restart.
pub(crate) mod decide;
mod finish;
mod forge;
mod live;
pub(crate) use live::Active;
pub(crate) mod operation;
mod owner;
pub(crate) mod record;
mod resume;
mod start;
mod step;

pub use record::RevertRecord;

#[cfg(test)]
pub(crate) mod tests;
