//! Quay's core: the model every Quay client renders, which does no I/O and
//! returns [`Effect`]s for a runtime or the shell to run, as
//! `docs/design/quay.md` describes.
pub mod effects;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
pub mod messages;
mod model;
pub mod removals;
pub mod replica;
pub mod settings;
pub mod starts;
mod time;
mod transcript;
pub mod views;
pub mod writes;

pub use effects::Effect;
pub use messages::Msg;
pub use model::{Config, Model};
