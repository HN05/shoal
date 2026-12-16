//! JSON-RPC 2.0 messages: what a client sends, told apart precisely enough
//! to answer each mistake with its standard error, and what the server
//! sends back.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const JSONRPC: &str = "2.0";

/// The JSON-RPC and LSP error codes the server answers with.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// LSP's code for a request before `initialize`.
    pub const SERVER_NOT_INITIALIZED: i64 = -32002;
    /// LSP's code for a request that `$/cancelRequest` cancelled.
    pub const REQUEST_CANCELLED: i64 = -32800;
    /// Every failure Shoal reports, told apart by `error.data.code`. It lies
    /// outside the range JSON-RPC reserves.
    pub const SHOAL_FAILURE: i64 = 1;
}

/// A request's ID, which its response repeats.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    String(String),
}

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Request {
        id: Id,
        method: String,
        params: Params,
    },
    Notification {
        method: String,
        params: Params,
    },
    /// A response to a request the server never sends, which it ignores.
    Response,
    /// A message the server answers with `INVALID_REQUEST`, under its ID
    /// where it gave a valid one.
    Invalid {
        id: Option<Id>,
        reason: String,
    },
}

/// A message's `params`, which the server takes only by name.
#[derive(Debug, PartialEq)]
pub enum Params {
    Named(Map<String, Value>),
    /// Positional or scalar parameters, refused with `INVALID_PARAMS`.
    Other,
}

impl Incoming {
    pub fn classify(message: Value) -> Self {
        let Value::Object(mut message) = message else {
            return Self::invalid(
                None,
                "a message is a JSON object; batches are not supported",
            );
        };
        let id = match message.remove("id") {
            None => None,
            Some(id) => match serde_json::from_value::<Id>(id) {
                Ok(id) => Some(id),
                Err(_) => return Self::invalid(None, "an ID is an integer or a string"),
            },
        };
        if message.get("jsonrpc").and_then(Value::as_str) != Some(JSONRPC) {
            return Self::invalid(id, "`jsonrpc` must be \"2.0\"");
        }
        let params = match message.remove("params") {
            None => Params::Named(Map::new()),
            Some(Value::Object(params)) => Params::Named(params),
            Some(_) => Params::Other,
        };
        match (message.remove("method"), id) {
            (Some(Value::String(method)), Some(id)) => Self::Request { id, method, params },
            (Some(Value::String(method)), None) => Self::Notification { method, params },
            (Some(_), id) => Self::invalid(id, "`method` must be a string"),
            (None, Some(_)) if message.contains_key("result") || message.contains_key("error") => {
                Self::Response
            }
            (None, id) => Self::invalid(id, "a request names its `method`"),
        }
    }

    fn invalid(id: Option<Id>, reason: &str) -> Self {
        Self::Invalid {
            id,
            reason: reason.into(),
        }
    }
}

/// An error object, whose `data` carries a Shoal failure's details.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ErrorObject {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl ErrorObject {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Value),
    Error(ErrorObject),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Outgoing {
    Response {
        jsonrpc: &'static str,
        /// Null only for a message whose ID the server could not read.
        id: Option<Id>,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Notification {
        jsonrpc: &'static str,
        method: &'static str,
        params: Value,
    },
}

impl Outgoing {
    pub fn response(id: Option<Id>, outcome: Outcome) -> Self {
        Self::Response {
            jsonrpc: JSONRPC,
            id,
            outcome,
        }
    }

    pub fn error(id: Option<Id>, error: ErrorObject) -> Self {
        Self::response(id, Outcome::Error(error))
    }

    pub fn notification(method: &'static str, params: Value) -> Self {
        Self::Notification {
            jsonrpc: JSONRPC,
            method,
            params,
        }
    }
}

#[cfg(test)]
mod tests;
