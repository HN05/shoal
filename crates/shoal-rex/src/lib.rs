//! A client for Shoal's dedicated Rex server: a control connection that follows the server's
//! sessions and a block stream that delivers one terminal's snapshot and output. The wire formats
//! follow the API reference that the pinned server serves at `/llms.txt`.

pub mod control;
pub mod data;
mod error;
mod ids;
mod socket;

pub use error::{Error, Result};
pub use ids::{BlockId, BlockRef, ClientId, SessionId, WindowId};

/// The Rex control API revision that Shoal pins. Shoal refuses servers that speak another one.
pub const API_REVISION: u64 = 31;
