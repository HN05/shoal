//! Resolves a parsed selector into the entity it names, for a caller,
//! through an interface per capability that the subsystem owning those
//! records provides. It answers only with what the caller reads.

pub mod daemon;
mod resolution;

pub use resolution::resolve;
