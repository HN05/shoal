//! How a failed call answers: the shared application error, whose `data`
//! names the failure's code and carries the details a client acts on.
use schemars::JsonSchema;
use serde::Serialize;
use shoal_protocol::{
    approvals::{Asking, DecisionStatus, OutsideReach, Undecided},
    connection::ProtocolMismatch,
    hub::routing::Queued,
    protocol::{ErrorCode, RemoteError},
};

/// A failure's `error.data`. Act on `code`, never on the message.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Failure {
    /// What failed: a daemon refusal's code, such as `not_found` or
    /// `scope_denied`, `approval_pending` or `approval_denied` for an
    /// approval the call waits on, `held` for a request the hub holds, or
    /// a code of the session itself, such as `protocol_mismatch`.
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Details {
    /// The approval request the call waits on or that denied it. Once it
    /// is approved, the same call goes ahead.
    Approval {
        request: Box<shoal_protocol::approvals::ApprovalRequest>,
    },
    /// The machine the hub holds the request for until it connects.
    Held { held: Queued },
    /// The spaces outside the caller's scope the call would reach.
    OutsideReach { asking: Vec<Asking> },
    /// The public protocol the client and the server speak.
    ProtocolMismatch { client: String, server: String },
}

/// A refusal of the session's own, such as an unsubscribe from a
/// subscription that does not run.
#[derive(Debug)]
pub struct Refused {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

/// Session failures that no daemon reports.
pub mod session {
    pub const PROTOCOL_MISMATCH: &str = "protocol_mismatch";
    pub const ALREADY_INITIALIZED: &str = "already_initialized";
    pub const NOT_INITIALIZED: &str = "not_initialized";
    pub const NO_SUBSCRIPTION: &str = "no_subscription";
    pub const INVALID_TARGET: &str = "invalid_target";
}

impl Failure {
    pub fn new(code: impl Into<String>, details: Option<Details>) -> Self {
        Self {
            code: code.into(),
            details,
        }
    }

    /// What `error`, a call's failure, reports.
    pub fn of(error: &anyhow::Error) -> Self {
        if let Some(refused) = error.downcast_ref::<Refused>() {
            return Self::new(refused.code, None);
        }
        if let Some(remote) = error.downcast_ref::<RemoteError>() {
            return Self::new(remote.code.to_string(), None);
        }
        if let Some(Undecided(request)) = error.downcast_ref::<Undecided>() {
            let code = match request.status {
                DecisionStatus::Denied => ErrorCode::ApprovalDenied.to_string(),
                _ => "approval_pending".into(),
            };
            let request = request.clone();
            return Self::new(code, Some(Details::Approval { request }));
        }
        if let Some(queued) = error.downcast_ref::<Queued>() {
            let held = queued.clone();
            return Self::new("held", Some(Details::Held { held }));
        }
        if let Some(outside) = error.downcast_ref::<OutsideReach>() {
            let asking = outside.asking.clone();
            let details = Details::OutsideReach { asking };
            return Self::new(ErrorCode::ScopeDenied.to_string(), Some(details));
        }
        if error.downcast_ref::<ProtocolMismatch>().is_some() {
            return Self::new(ErrorCode::ProtocolMismatch.to_string(), None);
        }
        Self::new(ErrorCode::OperationFailed.to_string(), None)
    }
}

#[cfg(test)]
mod tests;
