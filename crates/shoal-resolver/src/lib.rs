//! Resolves a parsed selector into the entity or the set it names,
//! answering a caller only with what it reads.

mod current;
pub mod daemon;
mod resolution;
mod sets;
#[cfg(test)]
mod stand_in;

pub use current::resolve_current;
pub use resolution::resolve;
pub use sets::resolve_set;
