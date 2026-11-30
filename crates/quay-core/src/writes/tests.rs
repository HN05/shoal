use shoal_protocol::{
    approvals::DecisionStatus,
    item_numbers::ItemNumber,
    model::SpaceKind,
    space_names::SpaceName,
    subscriptions::{Update, records::Record},
};

use super::{Accepted, Start, Write, Writes};
use crate::{
    fixtures::{REPOSITORY, approval, at, message, named, post, space, thread, workspace},
    replica::{Replica, ReplicaBatch, Source},
};

fn replica(records: Vec<Record>) -> Replica {
    let mut replica = Replica::default();
    let update = Update::Snapshot {
        records,
        resynced: false,
    };
    replica.apply(&ReplicaBatch::of_update(Source::local(), update, at(10)));
    replica
}

fn number(text: &str) -> ItemNumber {
    text.parse().unwrap()
}

fn pending_after(writes: &mut Writes, records: Vec<Record>) -> usize {
    writes.confirm(&replica(records));
    writes.pending().count()
}

#[test]
fn an_answer_is_confirmed_by_a_newer_post_of_the_user_with_its_text() {
    let asked = thread("w1", 1, 1, true, vec![post(4, "user", "yes", 5)]);
    let mut writes = Writes::default();
    let answer = Write::Answer {
        thread: number("1.1"),
        text: "yes".to_owned(),
    };
    writes.issue(
        answer,
        &replica(vec![Record::Thread(Box::new(asked.clone()))]),
        at(10),
    );
    // The older post with the same text confirms nothing.
    assert_eq!(
        pending_after(&mut writes, vec![Record::Thread(Box::new(asked))]),
        1
    );
    let answered = thread(
        "w1",
        1,
        1,
        false,
        vec![post(4, "user", "yes", 5), post(5, "user", "yes", 11)],
    );
    assert_eq!(
        pending_after(&mut writes, vec![Record::Thread(Box::new(answered))]),
        0
    );
}

#[test]
fn an_answer_to_a_thread_that_left_the_subscription_is_confirmed() {
    let asked = thread("w1", 1, 1, true, Vec::new());
    let mut writes = Writes::default();
    let answer = Write::Answer {
        thread: number("1.1"),
        text: "yes".to_owned(),
    };
    writes.issue(
        answer,
        &replica(vec![Record::Thread(Box::new(asked))]),
        at(10),
    );
    assert_eq!(pending_after(&mut writes, Vec::new()), 0);
}

#[test]
fn a_decision_is_confirmed_once_its_request_is_no_longer_pending() {
    let request = approval("w1", 1, 2);
    let mut writes = Writes::default();
    let decide = Write::Decide {
        approval: number("1.2"),
        approve: true,
    };
    let records = vec![Record::Approval(Box::new(request.clone()))];
    writes.issue(decide, &replica(records.clone()), at(10));
    assert_eq!(pending_after(&mut writes, records), 1);
    let mut decided = request;
    decided.status = DecisionStatus::Approved;
    assert_eq!(
        pending_after(&mut writes, vec![Record::Approval(Box::new(decided))]),
        0
    );
}

#[test]
fn a_message_is_confirmed_by_a_newer_alert_to_its_space() {
    let to = workspace("w1", 1, "fix", 0);
    let earlier = message(3, &to, "hello", 5);
    let mut writes = Writes::default();
    let send = Write::Message {
        space: to.space.id.clone(),
        text: "hello".to_owned(),
    };
    let records = vec![space(to.clone()), Record::Alert(earlier.clone())];
    writes.issue(send, &replica(records.clone()), at(10));
    assert_eq!(pending_after(&mut writes, records.clone()), 1);
    let mut with_new = records;
    with_new.push(Record::Alert(message(4, &to, "hello", 11)));
    assert_eq!(pending_after(&mut writes, with_new), 0);
}

#[test]
fn a_rename_is_confirmed_by_the_new_name() {
    let record = workspace("w1", 1, "fix", 0);
    let mut writes = Writes::default();
    let rename = Write::Rename {
        space: record.space.id.clone(),
        name: SpaceName::parse("Better").unwrap(),
    };
    writes.issue(rename, &replica(vec![space(record.clone())]), at(10));
    assert_eq!(
        writes
            .name_of(&record.space.id)
            .map(ToString::to_string)
            .as_deref(),
        Some("Better")
    );
    assert_eq!(pending_after(&mut writes, vec![space(record.clone())]), 1);
    assert_eq!(
        pending_after(&mut writes, vec![space(named(record, "Better"))]),
        0
    );
}

#[test]
fn a_start_is_confirmed_once_the_space_it_created_arrives() {
    let mut writes = Writes::default();
    let start = Write::Start(Start {
        repository: REPOSITORY.into(),
        environment: SpaceKind::Chat,
        branch: None,
        task: "Look".to_owned(),
    });
    let id = writes.issue(start, &replica(Vec::new()), at(10));
    let created = workspace("w9", 9, "look", 0);
    // Before the daemon answers, no space can confirm it.
    assert_eq!(pending_after(&mut writes, vec![space(created.clone())]), 1);
    let accepted = Accepted {
        created: Some(created.space.id.clone()),
    };
    writes.accept(id, accepted, &replica(Vec::new()));
    assert_eq!(writes.starts().count(), 1);
    assert_eq!(pending_after(&mut writes, vec![space(created)]), 0);
}

#[test]
fn a_refused_write_leaves_the_pending_ones() {
    let mut writes = Writes::default();
    let empty = replica(Vec::new());
    let rename = |name: &str| Write::Rename {
        space: "w1".into(),
        name: SpaceName::parse(name).unwrap(),
    };
    let first = writes.issue(rename("One"), &empty, at(10));
    writes.issue(rename("Two"), &empty, at(10));
    let refused = writes.refuse(first).unwrap();
    assert_eq!(refused.write, rename("One"));
    assert_eq!(
        writes
            .name_of(&"w1".into())
            .map(ToString::to_string)
            .as_deref(),
        Some("Two")
    );
    assert!(writes.refuse(first).is_none());
}
