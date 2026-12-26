use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    change_log::Sequence,
    labels::Labels,
    model::SpaceRef,
    space_names::SpaceName,
    subscriptions::{changes::Member, replica::Every},
    test_support,
};
use shoal_refs::BranchName;

use super::*;
use crate::{
    replica::tests::laptop,
    space_outlines::{
        OutlinedRepository, OutlinedWorktree,
        tests::{recorded, workspace},
    },
    test_support::write,
};

fn replica(members: Vec<Member>) -> Replica {
    let mut replica = Replica::default();
    let _ = replica.replace(Some(&laptop()), Sequence::new(1), members, &Every);
    replica
}

fn redrawn(state: &State, members: Vec<Member>) -> Redrawn {
    let mut redrawn = Redrawn::default();
    redrawn.redraw(state, &laptop(), &replica(members));
    redrawn
}

#[test]
fn an_outline_says_what_a_list_needs_of_a_space() {
    let mut repository = test_support::repository("app", "/checkouts/app".as_ref());
    repository.name = Some("app".into());
    repository.origin = Some("https://git.example/team/app.git".into());
    let origin = repository.origin_key();
    let repository = Member {
        record: Record::Repository(repository),
        spaces: Vec::new(),
    };
    let snapshot = test_support::workspace("fix", "app", "fix-login", "/work".as_ref());
    let mut space = test_support::space(&snapshot);
    space.labels = Labels::from(["urgent".to_owned()]);
    space.parent = Some(SpaceRef {
        id: SpaceId::from("chat"),
        ..SpaceRef::root()
    });

    let drawn = drawn(&replica(vec![recorded(space), repository]), &laptop());

    let expected = SpaceOutline {
        id: SpaceId::from("fix"),
        number: SpaceNumber::new(1),
        name: SpaceName::from("fix-login".to_owned()),
        labels: Labels::from(["urgent".to_owned()]),
        parent: SpaceId::from("chat"),
        repository: Some(OutlinedRepository {
            name: "app".into(),
            origin,
        }),
        worktree: Some(OutlinedWorktree {
            branch: Some(BranchName::from("fix-login")),
        }),
        unready: None,
    };
    assert_eq!(drawn.into_values().collect::<Vec<_>>(), [expected]);
}

#[test]
fn only_a_changed_outline_is_written_and_a_removed_or_hidden_space_loses_its_own() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let ids = ["kept", "renamed", "hidden", "removed"];
    let first = ids.map(|id| workspace(id, id)).to_vec();
    redrawn(&tx.state(), first).write(&tx);
    let mut hidden = test_support::workspace("hidden", "app", "hidden", "/work".as_ref());
    hidden.hidden = true;
    let second = vec![
        workspace("kept", "kept"),
        workspace("renamed", "other"),
        recorded(test_support::space(&hidden)),
    ];

    let redrawn = redrawn(&tx.state(), second.clone());

    let put: Vec<&str> = (redrawn.put.iter())
        .map(|stored| stored.space.id.as_str())
        .collect();
    let gone: Vec<&str> = redrawn.gone.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!((put, gone), (vec!["renamed"], vec!["hidden", "removed"]));
    redrawn.write(&tx);
    assert_eq!(
        super::tests::redrawn(&tx.state(), second),
        Redrawn::default()
    );
}
