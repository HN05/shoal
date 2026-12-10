use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::base64_bytes::Base64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DiffDisplay {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub color: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub patch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiffOutput {
    Stdout(Base64),
    Stderr(Base64),
    /// Git's exit code, the stream's last frame.
    Exited(i32),
}

impl DiffOutput {
    pub fn stdout(bytes: &[u8]) -> Self {
        Self::Stdout(Base64::encode(bytes))
    }

    pub fn stderr(bytes: &[u8]) -> Self {
        Self::Stderr(Base64::encode(bytes))
    }

    /// The frames of a diff read whole, such as a PR's from its forge:
    /// `bytes` in pieces that each fit a frame, then exit code 0.
    pub fn finished(bytes: &[u8]) -> Vec<Self> {
        let pieces = crate::protocol::byte_pieces(bytes);
        let output = pieces.iter().map(|piece| Self::stdout(piece));
        output.chain([Self::Exited(0)]).collect()
    }
}

#[cfg(test)]
mod tests;
