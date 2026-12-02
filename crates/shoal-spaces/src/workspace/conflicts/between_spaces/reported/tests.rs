use super::*;

pub(super) fn checks() -> Vec<StoredCheck> {
    vec![StoredCheck {
        head: CommitId::from("a".repeat(40)),
        other_head: CommitId::from("b".repeat(40)),
        branch: BranchName::from("topic"),
        sensitive: "digest".to_owned(),
    }]
}
