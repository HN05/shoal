use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ClientInfo;
use crate::{API_REVISION, ClientId, Error, Result};

pub(crate) const PATH: &str = "/api/control";
pub(crate) const SUBPROTOCOL: &str = "rex.control.v1";
const PROTOCOL: &str = "rex.control.v1";
const HELLO_LIMIT_BYTES: usize = 512;

#[derive(Serialize)]
struct Hello<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    api_revision: u64,
    client: &'a ClientInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    reconnect_token: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Welcome {
    protocol: String,
    pub limits: Limits,
    #[serde(default)]
    pub client: Option<WelcomeClient>,
    #[serde(default)]
    api_revision: u64,
    #[serde(default)]
    api_server_revision: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Limits {
    pub max_message_bytes: usize,
}

#[derive(Deserialize)]
pub(crate) struct WelcomeClient {
    pub id: ClientId,
    pub reconnect_token: String,
    #[serde(default)]
    pub resumed: bool,
}

impl std::fmt::Debug for WelcomeClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WelcomeClient")
            .field("id", &self.id)
            .field("resumed", &self.resumed)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize)]
struct Request<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    id: &'a str,
    method: &'a str,
    payload: &'a Value,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Incoming {
    Welcome(Welcome),
    Response(Response),
    Event {
        seq: u64,
        payload: Value,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Response {
    pub id: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub payload: Option<Value>,
    #[serde(default)]
    pub error: Option<WireError>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireError {
    code: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    status: u16,
}

pub(crate) fn hello(client: &ClientInfo, reconnect_token: Option<&str>) -> Result<String> {
    let text = serde_json::to_string(&Hello {
        kind: "hello",
        api_revision: API_REVISION,
        client,
        reconnect_token,
    })
    .map_err(Error::protocol)?;
    if text.len() >= HELLO_LIMIT_BYTES {
        return Err(Error::protocol(format!(
            "the hello is {} bytes, above Rex's limit of {HELLO_LIMIT_BYTES}. Shorten the \
             client's name or version",
            text.len()
        )));
    }
    Ok(text)
}

/// Accepts the server's first message if it serves the pinned API revision. The hello leaves
/// out a minimum revision, so an older server still welcomes the client and names its own.
pub(crate) fn welcome(text: &str) -> Result<Welcome> {
    let welcome = match serde_json::from_str(text) {
        Ok(Incoming::Welcome(welcome)) => welcome,
        Ok(_) => {
            return Err(Error::protocol(
                "the first control message was not a welcome",
            ));
        }
        Err(error) => return Err(Error::protocol(format!("invalid welcome: {error}"))),
    };
    if welcome.protocol != PROTOCOL {
        return Err(Error::protocol(format!(
            "unexpected control protocol {:?}",
            welcome.protocol
        )));
    }
    if welcome.api_server_revision != API_REVISION || welcome.api_revision != API_REVISION {
        return Err(Error::Revision {
            server: welcome.api_server_revision,
        });
    }
    if welcome.client.is_none() {
        return Err(Error::protocol("the welcome names no client"));
    }
    Ok(welcome)
}

pub(crate) fn request(id: &str, method: &str, payload: &Value, limit: usize) -> Result<String> {
    let text = serde_json::to_string(&Request {
        kind: "request",
        id,
        method,
        payload,
    })
    .map_err(Error::protocol)?;
    if text.len() > limit {
        return Err(Error::RequestTooLarge {
            method: method.to_owned(),
            bytes: text.len(),
            limit,
        });
    }
    Ok(text)
}

impl Response {
    pub(crate) fn into_result(self, method: &str) -> Result<Value> {
        if let Some(error) = self.error {
            return Err(Error::Api {
                method: method.to_owned(),
                code: error.code,
                status: error.status,
                message: error.message,
            });
        }
        Ok(self
            .payload
            .unwrap_or_else(|| Value::Object(Default::default())))
    }
}
