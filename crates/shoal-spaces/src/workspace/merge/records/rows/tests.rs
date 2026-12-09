use super::*;

/// Merges as their records keep them, one by each method.
pub(super) fn merges() -> Vec<StoredMerge> {
    let methods = [MergeMethod::Merge, MergeMethod::Rebase, MergeMethod::Squash];
    (1..)
        .zip(methods)
        .map(|(id, method)| StoredMerge {
            id,
            repository_id: RepositoryId::from("repo"),
            method,
            default_branch: BranchName::from("main"),
            workspace_id: SpaceId::from("work"),
            workspace: "Fix login".to_owned(),
            branch: BranchName::from("fix-login"),
            source_commit: CommitId::from("a".repeat(40)),
            previous_commit: CommitId::from("b".repeat(40)),
            result_commit: CommitId::from("c".repeat(40)),
            merged_at: UnixTime::from_seconds(1),
        })
        .collect()
}

fn merge(id: i64, default: &str) -> RecordedMerge {
    RecordedMerge {
        id,
        merge: LocalMerge {
            repository_id: RepositoryId::from("repo"),
            default_branch: BranchName::from(default),
            workspace_id: SpaceId::from("work"),
            workspace: "work".to_owned(),
            branch: BranchName::from("topic"),
            source: CommitId::from("a".repeat(40)),
            previous: CommitId::from("b".repeat(40)),
            result: CommitId::from("c".repeat(40)),
            method: MergeMethod::Merge,
        },
    }
}

#[test]
fn only_the_merges_into_the_default_branch_asked_for_are_listed() {
    let listed = into(
        vec![merge(1, "main"), merge(2, "trunk"), merge(3, "main")],
        &BranchName::from("main"),
    );
    let ids: Vec<_> = listed.iter().map(|recorded| recorded.id).collect();
    assert_eq!(ids, [1, 3]);
}
