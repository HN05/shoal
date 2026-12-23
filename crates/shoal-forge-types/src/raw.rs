use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

shoal_states::states!(
    HttpMethod: ValueEnum {
        Get => "GET",
        Post => "POST",
        Patch => "PATCH",
        Put => "PUT",
        Delete => "DELETE",
    }
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RawRequest {
    pub method: HttpMethod,
    pub path: String,
    pub body: Option<Value>,
}

impl RawRequest {
    /// The request of `path` with `body`, sent with `method`, by default
    /// POST with a body and GET without one as with curl, once
    /// [`RawRequest::check`] passes.
    pub fn new(method: Option<HttpMethod>, path: String, body: Option<Value>) -> Result<Self> {
        let method = method.unwrap_or(match body {
            Some(_) => HttpMethod::Post,
            None => HttpMethod::Get,
        });
        let request = Self { method, path, body };
        request.check()?;
        Ok(request)
    }

    pub fn check(&self) -> Result<()> {
        let path = self.path.trim_start_matches('/');
        let route = path.split(['?', '#']).next().unwrap_or_default();
        ensure!(!route.is_empty(), "the API path is empty");
        ensure!(
            !path.contains("://") && !path.chars().any(|c| c.is_whitespace() || c.is_control()),
            "the API path must be relative to the forge's API root, without spaces"
        );
        ensure!(
            !decoded(route)
                .split(['/', '\\'])
                .any(|part| matches!(part, "." | "..")),
            "the API path must not contain `.` or `..` segments"
        );
        Ok(())
    }
}

/// Servers and the proxies before them may each decode a path before
/// removing its dot segments, so decoding repeats until nothing changes.
fn decoded(text: &str) -> String {
    let mut text = text.to_owned();
    loop {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let hex = bytes
                .get(at + 1..at + 3)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            match (bytes[at], hex) {
                (b'%', Some(byte)) => {
                    out.push(byte);
                    at += 3;
                }
                (byte, _) => {
                    out.push(byte);
                    at += 1;
                }
            }
        }
        let next = String::from_utf8_lossy(&out).into_owned();
        if next == text {
            return text;
        }
        text = next;
    }
}

#[cfg(test)]
mod tests;
