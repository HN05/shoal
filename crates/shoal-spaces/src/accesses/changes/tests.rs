use super::*;

const NAMES: Names<'static> = Names {
    space: "s4",
    worktree: "w7",
};

fn holder(kept_by_others: bool) -> Standing {
    Standing {
        access: Some(Access::Write),
        holds: true,
        works_there: false,
        kept_by_others,
        copy: WorktreeCopy::Home,
    }
}

fn replica_reader(kept_by_others: bool) -> Standing {
    Standing {
        access: Some(Access::Read),
        holds: false,
        copy: WorktreeCopy::Replica,
        ..holder(kept_by_others)
    }
}

#[test]
fn a_holder_drops_its_hold_while_another_space_keeps_the_worktree() {
    assert!(changed_access(&holder(true), Access::Write, None, &NAMES).is_ok());
}

#[test]
fn the_last_holder_keeps_its_hold() {
    let error = changed_access(&holder(false), Access::Write, None, &NAMES).unwrap_err();
    assert!(
        error.to_string().contains("last space that holds w7"),
        "{error}"
    );
}

#[test]
fn the_space_working_in_a_worktree_keeps_its_hold() {
    let standing = Standing {
        works_there: true,
        ..holder(true)
    };
    let error = changed_access(&standing, Access::Write, None, &NAMES).unwrap_err();
    assert!(error.to_string().contains("works in w7"), "{error}");
}

#[test]
fn the_space_working_in_a_worktree_keeps_its_write_access() {
    let standing = Standing {
        works_there: true,
        ..holder(true)
    };
    let hold = WorktreeHold::default();
    let error = changed_access(&standing, Access::Read, Some(&hold), &NAMES).unwrap_err();
    assert!(error.to_string().contains("keeps write access"), "{error}");
    assert!(changed_access(&standing, Access::Write, Some(&hold), &NAMES).is_ok());
}

#[test]
fn the_last_holder_changes_its_access_and_reason() {
    let hold = WorktreeHold {
        reason: Some("reviews it".into()),
    };
    assert!(changed_access(&holder(false), Access::Read, Some(&hold), &NAMES).is_ok());
}

#[test]
fn the_last_holders_release_removes_the_worktree_for_every_space() {
    assert_eq!(
        released(&holder(false), &NAMES).unwrap(),
        Release::RemoveForAll
    );
    assert_eq!(released(&holder(true), &NAMES).unwrap(), Release::End);
}

#[test]
fn a_reader_without_a_hold_only_ends_its_access() {
    let reader = Standing {
        access: Some(Access::Read),
        holds: false,
        ..holder(false)
    };
    assert_eq!(released(&reader, &NAMES).unwrap(), Release::End);
}

#[test]
fn the_space_working_in_a_worktree_moves_out_before_its_release() {
    let worker = Standing {
        works_there: true,
        ..holder(false)
    };
    assert_eq!(released(&worker, &NAMES).unwrap(), Release::MoveOut);
}

#[test]
fn a_release_without_access_is_refused() {
    let stranger = Standing {
        access: None,
        holds: false,
        ..holder(true)
    };
    let error = released(&stranger, &NAMES).unwrap_err();
    assert!(error.to_string().contains("no access to w7"), "{error}");
}

#[test]
fn the_last_reader_of_a_replica_removes_it_for_every_space() {
    let release = released(&replica_reader(false), &NAMES).unwrap();
    assert_eq!(release, Release::RemoveForAll);
}

#[test]
fn a_reader_of_a_replica_another_space_reads_leaves_it() {
    let release = released(&replica_reader(true), &NAMES).unwrap();
    assert_eq!(release, Release::End);
}

#[test]
fn a_reader_of_its_home_leaves_it_to_the_space_that_holds_it() {
    let standing = Standing {
        copy: WorktreeCopy::Home,
        ..replica_reader(false)
    };
    assert_eq!(released(&standing, &NAMES).unwrap(), Release::End);
}

#[test]
fn the_last_holder_of_a_replica_drops_its_hold_and_keeps_its_access() {
    let standing = Standing {
        copy: WorktreeCopy::Replica,
        ..holder(false)
    };
    assert!(changed_access(&standing, Access::Read, None, &NAMES).is_ok());
}

#[test]
fn the_last_writer_of_a_replica_without_a_hold_removes_it_for_every_space() {
    let writer = Standing {
        access: Some(Access::Write),
        ..replica_reader(false)
    };
    assert_eq!(released(&writer, &NAMES).unwrap(), Release::RemoveForAll);
    let shared = Standing {
        access: Some(Access::Write),
        ..replica_reader(true)
    };
    assert_eq!(released(&shared, &NAMES).unwrap(), Release::End);
}
