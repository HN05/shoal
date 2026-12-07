use super::*;
use shoal_refs::CommitId;

use crate::time::UnixTime;

/// Kept branches as their records keep them.
pub(super) fn kept() -> Vec<Record> {
    vec![record("topic", 1)]
}

fn record(branch: &str, kept_at: i64) -> Record {
    Record {
        repository_id: RepositoryId::from("repo"),
        branch: BranchName::from(branch),
        head: CommitId::from("a".repeat(40)),
        kept_at: UnixTime::from_seconds(kept_at),
    }
}

#[test]
fn kept_branches_list_oldest_first_then_by_branch() {
    let listed = oldest_first(vec![record("b", 2), record("c", 1), record("a", 2)]);
    let branches: Vec<_> = listed.iter().map(|record| record.branch.as_str()).collect();
    assert_eq!(branches, ["c", "a", "b"]);
}
