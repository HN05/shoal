use super::{ConflictCheck, DiffRun};

#[test]
fn a_workspace_caller_that_controls_the_workspace_runs_its_diff_as_its_command() {
    assert_eq!(DiffRun::of(false, true), DiffRun::Command);
}

#[test]
fn a_caller_that_only_reads_the_workspace_runs_its_diff_as_a_plain_read() {
    assert_eq!(DiffRun::of(false, false), DiffRun::Read);
}

#[test]
fn a_chat_runs_its_diff_as_a_plain_read_even_of_a_workspace_it_controls() {
    assert_eq!(DiffRun::of(true, true), DiffRun::Read);
}

#[test]
fn a_settled_check_is_clean() {
    let mut check = ConflictCheck {
        workspace_id: "workspace".into(),
        target: "main".into(),
        target_commit: "target".into(),
        head: "head".into(),
        conflicts: true,
        files: vec!["src/lib.rs".into()],
        changed_on_both_sides: vec!["migrations/1.sql".into()],
    };
    check.settle();
    assert!(check.clean() && check.files.is_empty());
}
