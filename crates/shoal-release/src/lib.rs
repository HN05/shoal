//! Verifies that an executable is an official Shoal release for a component,
//! target and version, without running it.
//!
//! `scripts/release_signing.py` writes what this crate reads.

mod keys;
mod manifest;

pub use keys::TrustedKeys;
pub use manifest::{Artifact, Component, Manifest, Target};

/// The release asset that names each signed executable's digest.
pub const MANIFEST_ASSET: &str = "release-manifest.json";
/// The release asset that holds the manifest's signatures.
pub const SIGNATURES_ASSET: &str = "release-manifest.sig";

#[cfg(test)]
mod tests;
