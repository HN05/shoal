use super::*;

fn check(files: &[&str]) -> StoredCheck {
    StoredCheck {
        target: "main".to_owned(),
        target_commit: CommitId::from("a".repeat(40)),
        head: CommitId::from("b".repeat(40)),
        files: files.iter().map(|file| (*file).to_owned()).collect(),
    }
}

pub(super) fn checks() -> Vec<StoredCheck> {
    vec![
        check(&["Cargo.lock", "migrations/0042_users.sql"]),
        check(&[]),
    ]
}

#[test]
fn only_checks_that_found_files_are_listed() {
    let listed = finding_files(vec![
        (SpaceId::from("a"), check(&["Cargo.lock"]).into()),
        (SpaceId::from("b"), check(&[]).into()),
    ]);
    let ids: Vec<_> = listed.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["a"]);
}
