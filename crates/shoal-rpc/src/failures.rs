//! How a failed call answers: the shared application error, whose `data`
//! names the failure's code and carries the details a client acts on.
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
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
    #[schemars(schema_with = "failure_codes")]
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
    pub code: SessionCode,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

/// Declares [`SessionCode`], each with its spelling, and its `ALL`.
macro_rules! session_codes {
    ($($variant:ident => $code:literal,)*) => {
        /// A failure of the session's own, which no daemon reports.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum SessionCode {
            $($variant,)*
        }

        impl SessionCode {
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }
        }
    };
}

session_codes! {
    ProtocolMismatch => "protocol_mismatch",
    AlreadyInitialized => "already_initialized",
    NotInitialized => "not_initialized",
    NoSubscription => "no_subscription",
    InvalidTarget => "invalid_target",
    Busy => "busy",
}

/// An approval the call waits on, which no daemon refusal names.
pub const APPROVAL_PENDING: &str = "approval_pending";
/// A request the hub holds for an offline machine.
pub const HELD: &str = "held";

/// The schema of a failure's code: every code a daemon refusal, a wait or
/// the session gives.
fn failure_codes(generator: &mut SchemaGenerator) -> Schema {
    // The first branch of `ErrorCode`'s open enum lists its known codes.
    let refusals = ErrorCode::json_schema(generator).to_value();
    let known = refusals["anyOf"][0]["enum"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut codes: Vec<&str> = (known.iter().filter_map(serde_json::Value::as_str))
        .chain([APPROVAL_PENDING, HELD])
        .chain(SessionCode::ALL.iter().map(|code| code.as_str()))
        .collect();
    codes.sort_unstable();
    codes.dedup();
    json_schema!({ "type": "string", "enum": codes })
}

impl Failure {
    pub fn new(code: impl Into<String>, details: Option<Details>) -> Self {
        Self {
            code: code.into(),
            details,
        }
    }

    pub fn of(error: &anyhow::Error) -> Self {
        if let Some(refused) = error.downcast_ref::<Refused>() {
            return Self::new(refused.code.as_str(), None);
        }
        if let Some(remote) = error.downcast_ref::<RemoteError>() {
            // The schema lists the known codes, so a code this release does
            // not know reads as the failure without a more specific code.
            let code = match &remote.code {
                ErrorCode::Unknown(_) => ErrorCode::OperationFailed,
                known => known.clone(),
            };
            return Self::new(code.to_string(), None);
        }
        if let Some(Undecided(request)) = error.downcast_ref::<Undecided>() {
            let code = match request.status {
                DecisionStatus::Denied => ErrorCode::ApprovalDenied.to_string(),
                _ => APPROVAL_PENDING.into(),
            };
            let request = request.clone();
            return Self::new(code, Some(Details::Approval { request }));
        }
        if let Some(queued) = error.downcast_ref::<Queued>() {
            let held = queued.clone();
            return Self::new(HELD, Some(Details::Held { held }));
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
