use std::path::Path;

use serde_json::json;
use shoal_ids::member_ids::MemberId;

use super::super::{Every, Replica};
use crate::change_log::Sequence;
use crate::subscriptions::changes::{Change, Changes, Member};
use crate::subscriptions::records::{Record, SpaceRecord};
use crate::threads::Thread;

fn machine(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn hold(replica: &mut Replica, machine: &MemberId, records: Vec<Record>) {
    let changes = (records.into_iter())
        .map(|record| {
            let member = Member {
                record,
                spaces: Vec::new(),
            };
            Change::Put(Box::new(member))
        })
        .collect();
    let changes = Changes {
        machine: Some(machine.clone()),
        sequence: Sequence::new(1),
        changes,
    };
    replica.apply(&changes, &Every);
}

fn chat(id: &str) -> Record {
    let space = crate::test_support::chat(id, None, "chat", Path::new("/src"));
    Record::Space(Box::new(SpaceRecord { space, agent: None }))
}

/// A thread opened in space `space`, numbered `s<number>/t1` there, with
/// the name its copy gives it.
fn thread(space: &str, number: u32, name: &str) -> Record {
    let thread: Thread = serde_json::from_value(json!({
        "id": number, "space_number": number, "item": 1, "space_id": space,
        "space": space, "kind": "question", "name": name, "opener": "space",
        "holder": {"kind": "user"}, "created_at": 0,
    }))
    .unwrap();
    Record::Thread(Box::new(thread))
}

fn names(threads: &[&Thread]) -> Vec<String> {
    threads.iter().map(|thread| thread.name.clone()).collect()
}

#[test]
fn a_thread_shows_once_as_the_machine_of_its_space_holds_it() {
    let (first, owner) = (machine("a"), machine("b"));
    let mut replica = Replica::default();
    hold(&mut replica, &first, vec![thread("s1", 1, "party's copy")]);
    hold(
        &mut replica,
        &owner,
        vec![chat("s1"), thread("s1", 1, "owner's copy")],
    );
    hold(
        &mut replica,
        &first,
        vec![thread("s2", 2, "another thread")],
    );
    assert_eq!(
        names(&replica.threads()),
        ["owner's copy", "another thread"]
    );
}

#[test]
fn a_thread_without_its_spaces_machine_shows_the_lowest_machines_copy() {
    let mut replica = Replica::default();
    hold(
        &mut replica,
        &machine("b"),
        vec![thread("s1", 1, "b's copy")],
    );
    hold(
        &mut replica,
        &machine("a"),
        vec![thread("s1", 1, "a's copy")],
    );
    assert_eq!(names(&replica.threads()), ["a's copy"]);
}

fn repository(id: &str) -> Record {
    Record::Repository(crate::test_support::repository(id, Path::new("/src")))
}

/// Each entry's repository here and the IDs of its copies elsewhere.
fn entries(
    replica: &Replica,
    here: &MemberId,
    origins: &[(&str, &str)],
) -> Vec<(Option<String>, Vec<String>)> {
    let origin = |(_, repository): super::MachineCopy<'_, crate::model::Repository>| {
        (origins.iter())
            .find(|(id, _)| repository.id.as_str() == *id)
            .map(|(_, origin)| *origin)
    };
    let grouped = replica.repositories_by_origin(Some(here), origin);
    (grouped.into_iter())
        .map(|entry| {
            let elsewhere = entry.elsewhere.iter();
            (
                entry.here.map(|repository| repository.id.to_string()),
                elsewhere.map(|(_, copy)| copy.id.to_string()).collect(),
            )
        })
        .collect()
}

#[test]
fn repositories_of_one_origin_show_as_one_entry() {
    let (here, other, third) = (machine("a"), machine("b"), machine("c"));
    let mut replica = Replica::default();
    hold(&mut replica, &here, vec![repository("r-here")]);
    hold(&mut replica, &other, vec![repository("r-other")]);
    hold(&mut replica, &third, vec![repository("r-third")]);
    let origins = [
        ("r-here", "forge/shoal"),
        ("r-other", "forge/shoal"),
        ("r-third", "forge/quay"),
    ];
    assert_eq!(
        entries(&replica, &here, &origins),
        [
            (Some("r-here".to_owned()), vec!["r-other".to_owned()]),
            (None, vec!["r-third".to_owned()]),
        ]
    );
}

#[test]
fn a_repository_without_an_origin_matches_no_other_machines() {
    let (here, other) = (machine("a"), machine("b"));
    let mut replica = Replica::default();
    hold(&mut replica, &here, vec![repository("r-here")]);
    hold(&mut replica, &other, vec![repository("r-other")]);
    assert_eq!(
        entries(&replica, &here, &[]),
        [
            (Some("r-here".to_owned()), Vec::new()),
            (None, vec!["r-other".to_owned()]),
        ]
    );
}
