//! Resolves a parsed selector into the entity or the set it names, for a
//! caller, through an interface per capability that the subsystem owning
//! those records provides. It answers only with what the caller reads.

pub mod daemon;
mod resolution;
mod sets;
#[cfg(test)]
mod stand_in;

pub use resolution::resolve;
pub use sets::resolve_set;
