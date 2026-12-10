use anyhow::Result;

use crate::transport::api::http_body;

pub(crate) trait Headed {
    fn status(&self) -> u16;
    /// `name` is lowercase.
    fn header(&self, name: &str) -> Option<&str>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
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
    pub fn success_body(&self) -> Result<&str> {
        http_body(self.status, &self.body)
    }

    pub fn success_text(&self) -> Result<Text> {
        Ok(Text {
            body: self.success_body()?.to_owned(),
            omitted: self.omitted,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text {
    pub body: String,
    pub omitted: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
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
    pub fn decoded(self) -> Response {
        Response {
            status: self.status,
            headers: self.headers,
            body: String::from_utf8_lossy(&self.body).into_owned(),
            omitted: self.omitted,
        }
    }

    pub fn success_bytes(self) -> Result<Vec<u8>> {
        http_body(self.status, &String::from_utf8_lossy(&self.body))?;
        Ok(self.body)
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header == name)
        .map(|(_, value)| value.as_str())
}
