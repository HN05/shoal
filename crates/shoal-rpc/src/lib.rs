//! Shoal's public API for programs and editor plugins: the methods
//! `shoal rpc` serves over JSON-RPC, declared once with their types, their
//! OpenRPC description, and the session that serves them through
//! `shoal-client`. See the [apps design](../../../docs/design/apps.md#the-public-api).
pub mod catalog;
pub mod coverage;
mod current;
pub mod declaration;
pub mod failures;
mod files;
pub mod framing;
pub mod lifecycle;
pub mod messages;
pub mod methods;
pub mod openrpc;
mod operations;
pub mod session;
mod wire;

/// The public protocol this release serves, `major.minor`, which a client
/// names exactly in `shoal/initialize`. Its minor number rises with every
/// change to a method, a parameter, a result, an error or a notification.
pub const PROTOCOL: &str = "0.34";

#[cfg(test)]
shoal_core::prepare_test_process!();
