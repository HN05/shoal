//! Resolves a parsed selector into the entity or the set it names,
//! answering a caller only with what it reads.

pub mod daemon;
mod resolution;
mod sets;
#[cfg(test)]
mod stand_in;

pub use resolution::resolve;
pub use sets::resolve_set;
