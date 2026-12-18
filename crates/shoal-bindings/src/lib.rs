//! Generates the files that the repository commits from Shoal's public API:
//! the OpenRPC document and the bindings generated from it.
//! See the [apps design](../../../docs/design/apps.md#the-committed-contract).
pub mod coverage;
pub mod document;
pub mod files;
pub mod model;
pub mod names;

use std::fmt;

use files::Generated;

/// Why the document gives no bindings: what it names, such as a method's
/// param, and what is wrong there.
#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub place: String,
    pub message: String,
}

impl Error {
    pub fn new(place: &str, message: impl Into<String>) -> Self {
        Self {
            place: place.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

impl std::error::Error for Error {}

/// Every generated file, from the checked-out source.
pub fn generate() -> Generated {
    let mut generated = Generated::default();
    let document = shoal_rpc::openrpc::text();
    generated.insert(shoal_rpc::openrpc::COMMITTED_PATH, document);
    generated
}

#[cfg(test)]
mod test_support;
