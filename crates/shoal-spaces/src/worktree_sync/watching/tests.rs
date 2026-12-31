use super::*;

#[test]
fn a_change_is_a_path_of_the_copy_unless_git_s_own() {
    let roots = &[PathBuf::from("/w")];

    assert_eq!(inside(roots, Path::new("/w/.git/index")), Inside::Git);
    assert_eq!(inside(roots, Path::new("/w/.git")), Inside::Git);
    assert_eq!(inside(roots, Path::new("/w")), Inside::Unnamed);
    let nested = Inside::Copy("src/.git".to_owned());
    assert_eq!(inside(roots, Path::new("/w/src/.git")), nested);
    let github = Inside::Copy(".github/ci.yml".to_owned());
    assert_eq!(inside(roots, Path::new("/w/.github/ci.yml")), github);
    assert_eq!(inside(roots, Path::new("/elsewhere/a")), Inside::Unnamed);
}

#[test]
fn changes_gather_per_worktree_until_taken() {
    let changes = Changes::default();
    let (first, second) = (WorktreeId::from("first"), WorktreeId::from("second"));

    changes.note(&first, Some("a".to_owned()));
    changes.note(&first, Some("a".to_owned()));
    changes.note(&first, Some("b".to_owned()));
    changes.note(&second, Some("c".to_owned()));
    changes.note(&second, None);
    changes.note(&second, Some("d".to_owned()));
    let taken = changes.take();

    let paths = Noted::Paths(["a", "b"].map(str::to_owned).into());
    assert_eq!(taken.get(&first), Some(&paths));
    assert_eq!(taken.get(&second), Some(&Noted::Unknown));
    assert!(changes.take().is_empty());
}

#[test]
fn too_many_paths_leave_the_change_unknown() {
    let mut noted = Noted::Paths(BTreeSet::new());

    for number in 0..=MAX_NOTED {
        noted.add(Some(number.to_string()));
    }

    assert_eq!(noted, Noted::Unknown);
}
