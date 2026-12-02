//! Generators of commits for the property tests of crates that use this one.
use proptest::prelude::*;

use crate::CommitId;

/// A full SHA-1 object name.
pub fn commit() -> impl Strategy<Value = CommitId> {
    "[0-9a-f]{40}".prop_map(CommitId::from)
}
