//! The selector language, which names one of Shoal's entities by a prefix
//! and a number, such as `s12` or `r12/ci2765`, a set through a chain of
//! steps, such as `m1/s:-done/pr` or `i42//i`, or the current one, such as
//! `.` or `s.`. A path names a member of each entity after them, such as
//! `s:blocked/name`, and a condition keeps a set's members, as in
//! `m[memory/free<2GiB]`.
//! `docs/design/cli.md` states the grammar.

mod completion;
mod current;
mod filters;
mod kinds;
mod leases;
mod paths;
mod positions;
mod predicates;
mod properties;
mod readers;
mod references;
mod refusals;
mod relations;
mod roots;
mod schema;
mod sections;
mod selectors;
mod sets;

pub use completion::{Accepts, Condition, Names, Typing, Word};
pub use current::Current;
pub use filters::{Filter, Filters, Term};
pub use kinds::Kind;
pub use leases::{LeaseField, LeaseKind, LeaseNaming};
pub use paths::{Entities, Member, Path};
pub use positions::Position;
pub use predicates::{Comparison, Op, Predicate, Value};
pub use properties::{Property, Type};
pub use readers::Reader;
pub use references::{Bracketed, Referent, Written, bracketed_spans, reference_spans, references};
pub use refusals::Refusal;
pub use relations::Relation;
pub use roots::Root;
pub use schema::{
    Described, Members, Narrowing, PropertySchema, Schema, SectionSchema, StepSchema,
};
pub use sections::Section;
pub use selectors::{
    Conversation, PostItem, RepositoryItem, ReviewItem, Reviewed, Selector, SpaceItem,
};
pub use sets::{Query, Set, Walk, Way};
