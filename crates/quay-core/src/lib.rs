//! Quay's core: the model every Quay client renders, the messages that
//! change it and the view model of each screen. It does no I/O and runs no
//! async runtime: [`Model::update`] returns [`Effect`]s for a runtime or the
//! shell to run. `docs/design/quay.md` describes Quay.
pub mod effects;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
pub mod messages;
mod model;
pub mod replica;
pub mod settings;
mod time;
mod transcript;
pub mod views;
pub mod writes;

pub use effects::Effect;
pub use messages::Msg;
pub use model::{Config, Model};
