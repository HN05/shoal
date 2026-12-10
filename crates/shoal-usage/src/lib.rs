//! The usage subsystem: one record per model response, which it keeps
//! forever as the change log's usage class, as `docs/design/usage.md`
//! describes.
mod entries;
mod migrations;
mod record;

pub use entries::{Made, append};
pub use migrations::SCHEMA;
pub use record::{Account, AccountHash, Agent, Login, Tokens, Tool, Usage};
