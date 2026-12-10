use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    /// Bytes Git wrote to its standard output, in standard base64.
    Stdout(String),
    /// Bytes Git wrote to its standard error, in standard base64.
    Stderr(String),
    /// Git's exit code, the stream's last frame.
    Exited(i32),
}

impl DiffOutput {
    pub fn stdout(bytes: &[u8]) -> Self {
        Self::Stdout(encode(bytes))
    }

    pub fn stderr(bytes: &[u8]) -> Self {
        Self::Stderr(encode(bytes))
    }

    /// The frames of a diff read whole, such as a PR's from its forge:
    /// `bytes` in pieces that each fit a frame, then exit code 0.
    pub fn finished(bytes: &[u8]) -> Vec<Self> {
        let pieces = crate::protocol::byte_pieces(bytes);
        let output = pieces.iter().map(|piece| Self::stdout(piece));
        output.chain([Self::Exited(0)]).collect()
    }
}

pub fn decode(data: &str) -> Result<Vec<u8>> {
    use base64::Engine as _;
    Ok(base64::engine::general_purpose::STANDARD.decode(data)?)
}

fn encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests;
