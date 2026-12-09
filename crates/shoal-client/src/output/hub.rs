//! What `shoal network` prints, and what a command for an offline machine's
//! space prints while the hub holds its request.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::pairing::Pairing;

/// A pairing code `shoal network pair` printed, with what the user should know
/// before using it, such as that it would cross the network unencrypted.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Paired {
    #[serde(flatten)]
    pub pairing: Pairing,
    /// The command that joins a machine with Shoal with the code.
    pub join: String,
    /// The command that installs the hub's version on a computer without
    /// Shoal and joins it with the code.
    pub installer: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}
