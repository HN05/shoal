use std::collections::HashSet;

use super::{Change, carried, parse};

fn change(authorship: &str, lines: &str) -> Change {
    Change {
        authorship: authorship.to_owned(),
        lines: lines.to_owned(),
    }
}

#[test]
fn each_commit_s_change_is_its_authorship_and_changed_lines() {
    let output = "\x1ea\x1fBump\n\ndiff --git a/v b/v\nindex 1..2 100644\n--- a/v\n+++ b/v\n\
        @@ -1 +1 @@\n-7\n+8\n\x1eb\x1fAdd\n\ndiff --git a/v b/v\n--- a/v\n+++ b/v\n@@ -2,0 +3 @@\n+9\n";
    let expected = HashSet::from([change("a\x1fBump", "-7\n+8"), change("b\x1fAdd", "+9")]);
    assert_eq!(parse(output), expected);
}

#[test]
fn a_path_whose_changes_the_target_holds_is_carried() {
    let head = HashSet::from([change("bump", "+8")]);
    let target = HashSet::from([change("bump", "+8"), change("later", "+9")]);
    assert!(carried(&head, &target));
}

#[test]
fn a_change_with_other_lines_under_the_same_authorship_is_not_carried() {
    let head = HashSet::from([change("bump", "+8")]);
    let target = HashSet::from([change("bump", "+9")]);
    assert!(!carried(&head, &target));
}

#[test]
fn a_change_of_another_authorship_is_not_carried() {
    let head = HashSet::from([change("bump", "+8")]);
    let target = HashSet::from([change("own bump", "+8")]);
    assert!(!carried(&head, &target));
}

#[test]
fn a_path_no_commit_of_head_changed_is_not_carried() {
    let target = HashSet::from([change("bump", "+8")]);
    assert!(!carried(&HashSet::new(), &target));
}
