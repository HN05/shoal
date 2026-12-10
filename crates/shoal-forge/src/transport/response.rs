//! A forge's HTTP response as a transport reads it.
use anyhow::Result;

use crate::transport::api::http_body;

/// The status and headers of a response, whatever its body.
pub(crate) trait Headed {
    fn status(&self) -> u16;
    /// The value of the header `name`, given in lowercase.
    fn header(&self, name: &str) -> Option<&str>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub status: u16,
    /// Names in lowercase, in the order received.
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// The bytes before `body` that the request's bound left out.
    pub omitted: u64,
}

impl Headed for Response {
    fn status(&self) -> u16 {
        self.status
    }

    fn header(&self, name: &str) -> Option<&str> {
        header(&self.headers, name)
    }
}

impl Response {
    /// The body of a successful response, or the error a failed one reports.
    pub fn success_body(&self) -> Result<&str> {
        http_body(self.status, &self.body)
    }

    /// The text of a successful response, or the error a failed one reports.
    pub fn success_text(&self) -> Result<Text> {
        Ok(Text {
            body: self.success_body()?.to_owned(),
            omitted: self.omitted,
        })
    }
}

/// A response's body read as text, which need not be JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text {
    pub body: String,
    /// The bytes before `body` that the request's bound left out.
    pub omitted: u64,
}

/// A response whose body is a file, kept as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub status: u16,
    /// Names in lowercase, in the order received.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The bytes before `body` that the request's bound left out.
    pub omitted: u64,
}

impl Headed for Fetched {
    fn status(&self) -> u16 {
        self.status
    }

    fn header(&self, name: &str) -> Option<&str> {
        header(&self.headers, name)
    }
}

impl Fetched {
    /// The response with its body read as UTF-8, any other bytes replaced.
    pub fn decoded(self) -> Response {
        Response {
            status: self.status,
            headers: self.headers,
            body: String::from_utf8_lossy(&self.body).into_owned(),
            omitted: self.omitted,
        }
    }

    /// The bytes of a successful response, or the error a failed one
    /// reports.
    pub fn success_bytes(self) -> Result<Vec<u8>> {
        http_body(self.status, &String::from_utf8_lossy(&self.body))?;
        Ok(self.body)
    }
}

/// The value of the header `name`, given in lowercase, among `headers`.
fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header == name)
        .map(|(_, value)| value.as_str())
}
