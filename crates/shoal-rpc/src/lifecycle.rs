//! `shoal/initialize`, which a connection sends once before any other
//! request and which the session answers itself.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::declaration::{Declaration, Effect};

/// Agree on the public protocol before any other request. A protocol other
/// than the server's fails with `protocol_mismatch`, naming both.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Initialize {
    /// The public protocol the client speaks, such as `0.1`.
    pub protocol: String,
    /// What the client is, such as `shoal.lua`, for diagnostics.
    pub client: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Initialized {
    /// The public protocol the server speaks.
    pub protocol: String,
    /// The Shoal release that serves it.
    pub version: String,
}

impl Declaration for Initialize {
    const NAME: &'static str = crate::session::INITIALIZE;
    const CLIENT: Option<&'static str> = None;
    const EFFECT: Effect = Effect::Read;
    type Result = Initialized;
}
