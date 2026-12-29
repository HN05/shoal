//! What the two sides say. [`Asked`] and [`Replied`] keep their shape in every
//! release, as do [`Ask::Status`] and the answers to it, so that a side learns
//! the other's version whatever that is. The rest changes with the release.
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::RunId;

#[derive(Debug, Serialize, Deserialize)]
pub struct Asked<A = Box<RawValue>> {
    pub version: String,
    pub ask: A,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Replied<A = Box<RawValue>> {
    pub version: String,
    pub answer: A,
}

/// `O` is the closed set of operations of a release.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask<O> {
    Status,
    Perform(Perform<O>),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Perform<O> {
    pub id: RunId,
    pub operation: O,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Status(Status),
    Done,
    Refused(Refusal),
}

/// The operations root's policy lets the caller use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub operations: Vec<OperationStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationStatus {
    pub name: String,
    /// Why this machine cannot run the operation now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Root's policy does not name the caller.
    Denied,
    /// The caller has another version than the service.
    Incompatible,
    /// The service cannot trust or read its policy.
    Misconfigured,
    /// The caller has too many requests open.
    Busy,
    Malformed(String),
    /// The run changed nothing.
    Rejected(String),
    /// The run may have taken effect. Asking for it again settles it.
    Unsettled(String),
}

#[cfg(test)]
mod tests;
