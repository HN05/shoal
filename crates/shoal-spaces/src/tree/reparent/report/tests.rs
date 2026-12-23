use super::{told_coordinator, told_parties};
use crate::model::{Reparented, SpaceRef};
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::Receiver;

fn named(name: &str) -> SpaceRef {
    SpaceRef {
        id: SpaceId::from(name),
        name: name.into(),
        worktree: None,
    }
}

fn moved(changed: bool) -> Reparented {
    Reparented {
        space: named("child"),
        from: named("lead"),
        to: SpaceRef::root(),
        changed,
    }
}

#[test]
fn each_coordinator_hears_once_but_the_party_that_moved_it() {
    let (lead, user) = (SpaceId::from("lead"), SpaceId::root());
    let elsewhere = Receiver::Elsewhere(SpaceId::from("far"));
    let parties = vec![
        Receiver::Here(lead.clone()),
        Receiver::Here(user.clone()),
        Receiver::Here(user.clone()),
        elsewhere.clone(),
    ];

    let told = told_parties(parties, &lead);

    assert_eq!(told, [Receiver::Here(user), elsewhere]);
}

#[test]
fn the_notice_names_both_places() {
    let text = told_coordinator(&moved(true));

    assert!(text.contains("from below lead to the top level"), "{text}");
}
