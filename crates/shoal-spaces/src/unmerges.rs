//! A workspace's unmerge, which the daemon records step by step, as
//! `docs/design/git.md` (Unmerge) describes.
pub(crate) mod decide;
mod finish;
mod operation;
mod owner;
pub(crate) mod record;
mod resume;
mod start;
mod step;

pub use operation::assign;
pub use record::UnmergeRecord;

#[cfg(test)]
pub(crate) mod tests;
