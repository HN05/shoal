//! The protocol of the privileged Linux service, the client its callers use
//! and what an installation of it consists of.
//! `docs/design/privileged.md` describes the service and its protocol.
mod client;
mod frame;
pub mod installation;
mod message;
mod run_id;

pub use client::{Client, Unavailable, Unperformed};
pub use frame::{MAX_FRAME, Timed, read_frame, write_frame};
pub use message::{Answer, Ask, Asked, OperationStatus, Perform, Refusal, Replied, Status};
pub use run_id::{InvalidRunId, RunId};

/// The release both sides must share for an operation.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
