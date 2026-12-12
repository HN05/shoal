//! The HTTP client a process sends every request through, with a connection
//! pool, kept addresses and holds per host, as
//! [`docs/design/forge.md`](../../../docs/design/forge.md) explains.
mod client;
mod diversion;
mod holds;
mod lazy;
mod proxies;
mod resolver;
mod tail;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use client::{Client, Failure, read_body, read_body_tail, websocket_tls};
pub use diversion::DIVERTED_FROM;
pub use holds::Unreachable;
pub use lazy::LazyClient;
pub use proxies::Proxies;
pub use reqwest::{Method, Request, RequestBuilder, Response, Url, header, multipart};
pub use resolver::{Lookup, SystemLookup};
