//! Resolves a parsed selector into the entity or the set it names,
//! answering a caller only with what it reads.

mod current;
pub mod daemon;
mod items;
mod lines;
mod properties;
mod references;
mod relations;
mod resolution;
mod rows;
mod sets;
#[cfg(test)]
mod stand_in;

pub use current::{containing_worktree, resolve_current};
pub use items::item_selectors;
pub use lines::status_lines;
pub use references::mention;
pub use relations::relation_counts;
pub use resolution::resolve;
pub use rows::{Viewing, view_rows, whole_paths};
pub use sets::{resolve_set, states, whole_selectors};
