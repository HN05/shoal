//! Shoal's public API for programs and editor plugins: the methods
//! `shoal rpc` serves over JSON-RPC, declared once with their types, their
//! OpenRPC description, and the session that serves them through
//! `shoal-client`. See the [apps design](../../../docs/design/apps.md#the-public-api).
pub mod framing;
pub mod messages;
pub mod wire;
