//! Generates the files that the repository commits from Shoal's public API:
//! the OpenRPC document and the client bindings generated from it. See the
//! [apps design](../../../docs/design/apps.md#the-committed-contract).
pub mod coverage;
pub mod files;

use files::Generated;

/// Every generated file, from the checked-out source.
pub fn generate() -> Generated {
    let mut generated = Generated::default();
    let document = shoal_rpc::openrpc::text();
    generated.insert(shoal_rpc::openrpc::COMMITTED_PATH, document);
    generated
}
