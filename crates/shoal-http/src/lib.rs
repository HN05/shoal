//! The HTTP client a process sends every request to a host through: one
//! connection pool per host, a resolver that keeps each host's addresses,
//! and a hold that stops requests to a host the network cannot reach. It
//! knows nothing of what the requests are for.
//! [`docs/design/forge.md`](../../../docs/design/forge.md) says why.
mod client;
mod diversion;
mod holds;
mod lazy;
mod proxies;
mod resolver;
mod tail;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use client::{Client, Failure, read_body, read_body_tail};
pub use diversion::DIVERTED_FROM;
pub use holds::Unreachable;
pub use lazy::LazyClient;
pub use proxies::Proxies;
pub use reqwest::{Method, Request, RequestBuilder, Response, Url, header, multipart};
pub use resolver::{Lookup, SystemLookup};
