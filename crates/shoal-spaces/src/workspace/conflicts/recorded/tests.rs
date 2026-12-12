use super::*;

fn check(worktree: &str, files: &[&str]) -> StoredCheck {
    StoredCheck {
        worktree_id: WorktreeId::from(worktree.to_owned()),
        target: "main".to_owned(),
        target_commit: CommitId::from("a".repeat(40)),
        head: CommitId::from("b".repeat(40)),
        files: files.iter().map(|file| (*file).to_owned()).collect(),
    }
}

/// Checks as their records keep them, one that found files and one that
/// found none.
pub(super) fn checks() -> Vec<StoredCheck> {
    vec![
        check("work-0", &["Cargo.lock", "migrations/0042_users.sql"]),
        check("work-1", &[]),
    ]
}

#[test]
fn only_checks_that_found_files_are_listed() {
    let listed = finding_files(vec![
        (SpaceId::from("a"), check("a", &["Cargo.lock"]).into()),
        (SpaceId::from("b"), check("b", &[]).into()),
    ]);
    let ids: Vec<_> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["a"]);
}
