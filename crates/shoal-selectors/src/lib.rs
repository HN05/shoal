//! The selector language, which names one of Shoal's entities by a prefix
//! and a number, such as `s12`, `pr42` or `r12/ci2765`, or a set one step
//! away, such as `m1/s:-done`: its parser, the closed table of steps and
//! filters, the check of a selector's kind against the position that takes
//! it, and how selectors print. `docs/design/cli.md` states the grammar.

mod filters;
mod kinds;
mod positions;
mod readers;
mod refusals;
mod relations;
mod selectors;
mod sets;

pub use filters::{Filter, Filters, Term};
pub use kinds::Kind;
pub use positions::Position;
pub use readers::Reader;
pub use refusals::Refusal;
pub use relations::Relation;
pub use selectors::{RepositoryItem, Selector, SpaceItem};
pub use sets::{Query, Set};
