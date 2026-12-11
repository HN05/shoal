use proptest::prelude::*;

use crate::CommitId;

pub fn commit() -> impl Strategy<Value = CommitId> {
    "[0-9a-f]{40}".prop_map(CommitId::from)
}
