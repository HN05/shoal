use super::super::fixtures::{creating, open};
use super::*;
use shoal_protocol::launches::settling::Answers;

/// A creation asks again for a branch name it was given that Git refuses,
/// saying why; a start refuses it.
#[test]
fn a_refused_typed_branch_name_is_asked_again() {
    let mut launch = Launch {
        branch: Some("fix..login".into()),
        ..Launch::default()
    };
    let step = settle(&mut launch, &creating()).unwrap();
    let OpenChoice::BranchName { refused } = open(step) else {
        panic!("no branch name asked");
    };
    let refused = refused.unwrap();
    assert!(refused.contains("not a valid Git branch name"), "{refused}");
    let start = Dialogue {
        answers: Answers::Picks,
        ..Dialogue::default()
    };
    assert!(settle(&mut launch, &start).is_err());
}
