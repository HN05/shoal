//! The selector language, which names one of Shoal's entities by a prefix
//! and a number, such as `s12`, `pr42` or `r12/ci2765`: its parser, the
//! check of a selector's kind against the position that takes it, and how
//! selectors print. `docs/design/cli.md` states the grammar.

mod kinds;
mod positions;
mod readers;
mod refusals;
mod selectors;

pub use kinds::Kind;
pub use positions::Position;
pub use readers::Reader;
pub use refusals::Refusal;
pub use selectors::{RepositoryItem, Selector, SpaceItem};
