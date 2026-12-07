//! How the store keeps a shared item's value: in the shape of its kind,
//! none for a removed item.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::hub::sharing;

use super::{Copy, Kind};

/// A shared item's value, in the shape of its kind.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SharedValue {
    /// A shared file's or local config's text.
    Text(String),
    /// A shared repository.
    Repository { url: String, name: String },
}

/// The copy of `S` whose key is `key`, whose value is `value` and whose
/// revision is `revision`.
pub(super) fn copy<S: Kind>(
    key: &str,
    value: Option<&SharedValue>,
    revision: i64,
) -> Result<Copy<S>> {
    Ok(sharing::Copy {
        key: key.parse()?,
        value: decode::<S>(value)?,
        revision,
    })
}

pub(super) fn encode<S: Kind>(value: Option<&S::Value>) -> Option<SharedValue> {
    value.map(S::stored)
}

pub(super) fn decode<S: Kind>(value: Option<&SharedValue>) -> Result<Option<S::Value>> {
    value.cloned().map(S::from_stored).transpose()
}

#[cfg(test)]
pub(super) mod tests;
