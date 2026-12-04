//! Percent-encoding: any bytes as a URL part, such as a query value or a
//! path that a link carries.
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC};

/// Every byte but the URL-unreserved ones, `A-Z a-z 0-9 - . _ ~`, which
/// mean the same in every part of a URL.
const RESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `bytes` with every byte but the URL-unreserved ones percent-encoded.
pub fn encoded(bytes: &[u8]) -> String {
    percent_encoding::percent_encode(bytes, RESERVED).to_string()
}

#[cfg(test)]
mod tests;
