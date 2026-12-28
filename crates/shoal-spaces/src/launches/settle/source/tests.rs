use super::*;

#[test]
fn a_start_naming_nothing_asks_its_source_or_begins_as_a_chat() {
    let start = Dialogue::default();
    let picked = source(&Launch::default(), &start, true).unwrap();
    assert_eq!(picked, Source::Pick);
    let new_branch = Dialogue {
        source: Some(PickedSource::NewBranch),
        ..start.clone()
    };
    let begins = source(&Launch::default(), &new_branch, true).unwrap();
    assert_eq!(begins, Source::Settled);
    let based = Launch {
        base: Some("main".into()),
        ..Launch::default()
    };
    let begins = source(&based, &new_branch, true).unwrap();
    assert_eq!(begins, Source::Settled);
    let placed = Launch {
        path: Some("../placed".into()),
        ..Launch::default()
    };
    let refused = source(&placed, &new_branch, true).unwrap_err();
    assert!(refused.to_string().starts_with("--path "), "{refused}");
    assert_eq!(
        source(&Launch::default(), &start, false).unwrap(),
        Source::Settled
    );
}

#[test]
fn an_existing_branch_source_asks_for_the_branch() {
    let existing = Dialogue {
        source: Some(PickedSource::ExistingBranch),
        ..Dialogue::default()
    };
    assert_eq!(
        source(&Launch::default(), &existing, true).unwrap(),
        Source::Branch
    );
}
