use super::super::fixtures::creating;
use super::*;

/// A start that names nothing asks for its source, and one whose caller
/// picked a new branch begins as a chat, which refuses a base.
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
    let refused = source(&based, &new_branch, true).unwrap_err();
    assert!(refused.to_string().starts_with("--base "), "{refused}");
    assert_eq!(
        source(&Launch::default(), &start, false).unwrap(),
        Source::Settled
    );
}

/// A creation needs a branch: it asks the source, then the new branch's
/// name, and without a terminal it is refused naming the flags that give
/// one.
#[test]
fn a_creation_asks_for_its_branch_or_is_refused() {
    let unnamed = Dialogue {
        source: None,
        ..creating()
    };
    let launch = Launch::default();
    assert_eq!(source(&launch, &unnamed, true).unwrap(), Source::Pick);
    assert_eq!(source(&launch, &creating(), true).unwrap(), Source::Name);
    let refused = source(&launch, &unnamed, false).unwrap_err();
    assert!(refused.to_string().contains("--branch"), "{refused}");
    let named = Launch {
        branch: Some("fix".into()),
        ..Launch::default()
    };
    assert_eq!(source(&named, &creating(), true).unwrap(), Source::Settled);
}

/// An existing branch picked as the source is picked among the branches
/// next, for a start and a creation alike.
#[test]
fn an_existing_branch_source_asks_for_the_branch() {
    for starts in [Starts::Agent, Starts::Workspace] {
        let existing = Dialogue {
            starts,
            source: Some(PickedSource::ExistingBranch),
            ..creating()
        };
        assert_eq!(
            source(&Launch::default(), &existing, true).unwrap(),
            Source::Branch
        );
    }
}
