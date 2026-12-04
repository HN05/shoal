use super::*;

#[test]
fn a_committed_revert_succeeds() {
    outcome(Reverted::Committed).unwrap();
}

#[test]
fn a_conflicting_revert_names_the_files_the_base_changed() {
    let paths = vec!["src/a.rs".into(), "README.md".into()];
    let error = outcome(Reverted::Conflicts(paths)).unwrap_err();
    assert!(
        error.to_string().ends_with("src/a.rs, README.md"),
        "{error}"
    );
}
