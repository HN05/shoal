use super::*;

fn worktree(id: &str) -> WorktreeId {
    WorktreeId::from(id.to_owned())
}

fn target(worktree: &WorktreeId, accessed: bool) -> Target<'_> {
    Target {
        worktree,
        label: "w7".to_owned(),
        accessed,
        worker: None,
    }
}

#[test]
fn a_space_moves_into_a_worktree_it_has_access_to() {
    let (here, there) = (worktree("here"), worktree("there"));
    assert!(checked_move("fix", Some(&here), Some(&target(&there, true))).is_ok());
    assert!(checked_move("fix", Some(&here), None).is_ok());
}

#[test]
fn a_space_stays_out_of_a_worktree_it_has_no_access_to() {
    let there = worktree("there");
    let error = checked_move("fix", None, Some(&target(&there, false))).unwrap_err();
    assert!(error.to_string().contains("no access to w7"), "{error}");
}

#[test]
fn a_space_stays_out_of_a_worktree_another_space_works_in() {
    let there = worktree("there");
    let worked = Target {
        worker: Some("docs".into()),
        ..target(&there, true)
    };
    let error = checked_move("fix", None, Some(&worked)).unwrap_err();
    assert!(error.to_string().contains("docs works in w7"), "{error}");
}

#[test]
fn a_move_into_where_the_space_works_already_is_refused() {
    let here = worktree("here");
    let error = checked_move("fix", Some(&here), Some(&target(&here, true))).unwrap_err();
    assert!(error.to_string().contains("works in w7 already"), "{error}");
    let error = checked_move("fix", None, None).unwrap_err();
    assert!(error.to_string().contains("checkout already"), "{error}");
}
