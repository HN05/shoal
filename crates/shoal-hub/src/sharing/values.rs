use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::hub::sharing;

use super::{Copy, Kind};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SharedValue {
    Text(String),
    Repository { url: String, name: String },
}

pub(super) fn copy<S: Kind>(
    key: &str,
    value: Option<&SharedValue>,
    revision: i64,
) -> Result<Copy<S>> {
    Ok(sharing::Copy {
        key: S::stored_key(key)?,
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
