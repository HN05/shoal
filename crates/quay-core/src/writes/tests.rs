use serde_json::json;
use shoal_protocol::{
    approvals::DecisionStatus,
    item_numbers::ItemNumber,
    space_names::SpaceName,
    subscriptions::{Update, records::Record},
};

use super::{Accepted, Pick, ShownRequest, Start, Write, WriteId, Writes};
use crate::{
    fixtures::{REPOSITORY, alert, approval, at, named, post, space, thread, workspace},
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
    let (space, item) = text.split_once('.').unwrap();
    ItemNumber {
        space: space.parse().unwrap(),
        item: item.parse().unwrap(),
    }
}

fn pending_after(writes: &mut Writes, records: Vec<Record>) -> usize {
    writes.confirm(&replica(records));
    writes.pending().count()
}

fn accept(writes: &mut Writes, id: WriteId, records: Vec<Record>) {
    writes.accept(id, Accepted::default(), &replica(records));
}

fn rename(space: &str, name: &str) -> Write {
    Write::Rename {
        space: space.into(),
        name: SpaceName::parse(name).unwrap(),
    }
}

fn answer(text: &str) -> Write {
    Write::Answer {
        thread: number("1.1"),
        text: text.to_owned(),
    }
}

#[test]
fn an_answer_is_confirmed_by_a_newer_post_of_the_user_with_its_text() {
    let asked = thread("w1", 1, 1, true, vec![post(4, "user", "yes", 5)]);
    let mut writes = Writes::default();
    let records = vec![Record::Thread(Box::new(asked))];
    let id = writes.issue(answer("yes"), &replica(records.clone()), at(10));
    accept(&mut writes, id, records.clone());
    assert_eq!(pending_after(&mut writes, records), 1);
    let posts = vec![post(4, "user", "yes", 5), post(5, "user", "yes", 11)];
    let answered = thread("w1", 1, 1, false, posts);
    let answered = vec![Record::Thread(Box::new(answered))];
    assert_eq!(pending_after(&mut writes, answered), 0);
}

#[test]
fn a_pick_is_confirmed_by_the_users_answer_to_its_post() {
    let offer = post(3, "space", "Which?", 4);
    let asked = thread("w1", 1, 1, true, vec![offer.clone()]);
    let mut writes = Writes::default();
    let records = vec![Record::Thread(Box::new(asked))];
    let pick = Write::Pick(Pick {
        thread: number("1.1"),
        post: 3,
        action: "2".to_owned(),
        label: "Postgres".to_owned(),
    });
    let id = writes.issue(pick, &replica(records.clone()), at(10));
    accept(&mut writes, id, records.clone());
    assert_eq!(pending_after(&mut writes, records), 1);
    let answering = |action: &str| {
        let mut answer = post(4, "user", "Postgres", 11);
        answer["answer"] = serde_json::json!({"post": 3, "action": action});
        let answered = thread("w1", 1, 1, false, vec![offer.clone(), answer]);
        vec![Record::Thread(Box::new(answered))]
    };
    assert_eq!(pending_after(&mut writes, answering("1")), 1);
    assert_eq!(pending_after(&mut writes, answering("2")), 0);
}

#[test]
fn a_change_confirms_nothing_before_the_daemon_accepts_the_write() {
    let asked = thread("w1", 1, 1, true, Vec::new());
    let mut writes = Writes::default();
    let id = writes.issue(
        answer("yes"),
        &replica(vec![Record::Thread(Box::new(asked))]),
        at(10),
    );
    // Another client resolved the thread, which leaves the subscription.
    assert_eq!(pending_after(&mut writes, Vec::new()), 1);
    assert!(writes.refuse(id).is_some());
    let id = writes.issue(answer("yes"), &replica(Vec::new()), at(10));
    accept(&mut writes, id, Vec::new());
    assert_eq!(writes.pending().count(), 0);
}

#[test]
fn a_decision_is_confirmed_once_its_request_is_no_longer_pending() {
    let request = approval("w1", 1, 2);
    let mut writes = Writes::default();
    let decide = Write::Decide {
        shown: ShownRequest::new(request.clone()),
        approve: true,
    };
    let records = vec![Record::Approval(Box::new(request.clone()))];
    let id = writes.issue(decide, &replica(records.clone()), at(10));
    accept(&mut writes, id, records.clone());
    assert_eq!(pending_after(&mut writes, records), 1);
    let mut decided = request;
    decided.status = DecisionStatus::Approved;
    let decided = vec![Record::Approval(Box::new(decided))];
    assert_eq!(pending_after(&mut writes, decided), 0);
}

#[test]
fn a_message_is_confirmed_once_the_daemon_accepts_it() {
    let mut writes = Writes::default();
    let send = Write::Message {
        space: "w1".into(),
        text: "hello".to_owned(),
    };
    let id = writes.issue(send, &replica(Vec::new()), at(10));
    assert_eq!(pending_after(&mut writes, Vec::new()), 1);
    accept(&mut writes, id, Vec::new());
    assert_eq!(writes.pending().count(), 0);
}

#[test]
fn a_mark_as_read_is_confirmed_once_no_alert_it_names_is_unread() {
    let unread = alert(1, "push_failed", "push failed");
    let mut read = unread.clone();
    read.read = true;
    let mut writes = Writes::default();
    let listed = vec![Record::Alert(unread.clone())];
    let id = writes.issue(
        Write::ReadAlerts(vec![unread.clone()]),
        &replica(listed.clone()),
        at(10),
    );
    assert!(writes.reads(&unread));
    accept(&mut writes, id, listed);
    assert_eq!(writes.pending().count(), 1);
    assert_eq!(pending_after(&mut writes, vec![Record::Alert(read)]), 0);
}

#[test]
fn a_mark_as_read_leaves_another_machine_s_alert_of_the_same_number() {
    let here = alert(1, "push_failed", "push failed");
    let mut elsewhere = here.clone();
    elsewhere.machine = Some(serde_json::from_value(json!({"id": "m2", "name": "mini"})).unwrap());
    let mut writes = Writes::default();
    writes.issue(Write::ReadAlerts(vec![here]), &replica(Vec::new()), at(10));
    assert!(!writes.reads(&elsewhere));
}

#[test]
fn a_rename_is_confirmed_once_the_daemon_accepts_it() {
    let record = workspace("w1", 1, "fix", 0);
    let mut writes = Writes::default();
    let records = vec![space(record.clone())];
    let id = writes.issue(rename("w1", "Better"), &replica(records.clone()), at(10));
    let shown = |writes: &Writes| writes.name_of(&"w1".into()).map(ToString::to_string);
    assert_eq!(shown(&writes).as_deref(), Some("Better"));
    // Another client renamed it again before any update showed this name.
    let renamed_again = vec![space(named(record, "Other"))];
    assert_eq!(pending_after(&mut writes, renamed_again.clone()), 1);
    accept(&mut writes, id, renamed_again);
    assert_eq!(shown(&writes), None);
}

#[test]
fn a_later_rename_replaces_a_pending_one() {
    let mut writes = Writes::default();
    let empty = replica(Vec::new());
    let first = writes.issue(rename("w1", "One"), &empty, at(10));
    let second = writes.issue(rename("w1", "Two"), &empty, at(10));
    writes.issue(rename("w2", "Other"), &empty, at(10));
    assert_eq!(writes.pending().count(), 2);
    assert!(writes.refuse(first).is_none());
    let renamed = workspace("w1", 1, "fix", 0);
    accept(&mut writes, second, Vec::new());
    assert_eq!(
        pending_after(&mut writes, vec![space(named(renamed, "Two"))]),
        1
    );
}

#[test]
fn a_start_is_confirmed_once_the_space_it_created_arrives() {
    let mut writes = Writes::default();
    let start = Write::Start(Start {
        repository: REPOSITORY.into(),
        branch: None,
        unsent_branch: None,
        task: "Look".to_owned(),
        mode: None,
        agent: None,
        item: None,
    });
    let id = writes.issue(start, &replica(Vec::new()), at(10));
    let created = workspace("w9", 9, "look", 0);
    assert_eq!(pending_after(&mut writes, vec![space(created.clone())]), 1);
    let accepted = Accepted {
        created: Some(created.space.id.clone()),
        ..Accepted::default()
    };
    writes.accept(id, accepted, &replica(Vec::new()));
    assert_eq!(writes.starts().count(), 1);
    assert_eq!(pending_after(&mut writes, vec![space(created)]), 0);
}

#[test]
fn a_refused_write_leaves_the_pending_ones() {
    let mut writes = Writes::default();
    let empty = replica(Vec::new());
    let first = writes.issue(rename("w1", "One"), &empty, at(10));
    writes.issue(rename("w2", "Two"), &empty, at(10));
    assert_eq!(writes.refuse(first).unwrap().write, rename("w1", "One"));
    assert_eq!(writes.pending().count(), 1);
    assert!(writes.refuse(first).is_none());
}

#[test]
fn a_shown_request_is_its_record_not_its_number() {
    let shown = approval("w1", 1, 2);
    let mut reused = shown.clone();
    reused.created_at = at(50);
    assert_eq!(
        ShownRequest::new(shown.clone()),
        ShownRequest::new(shown.clone())
    );
    assert_ne!(ShownRequest::new(shown), ShownRequest::new(reused));
}

#[test]
fn a_decision_follows_its_request_not_a_replacement_under_its_number() {
    let shown = approval("w1", 1, 2);
    let mut replacement = shown.clone();
    replacement.created_at = at(50);
    let mut writes = Writes::default();
    let decide = Write::Decide {
        shown: ShownRequest::new(shown.clone()),
        approve: true,
    };
    let id = writes.issue(
        decide,
        &replica(vec![Record::Approval(Box::new(shown.clone()))]),
        at(10),
    );
    assert_eq!(writes.decision_on(&shown), Some(true));
    assert_eq!(writes.decision_on(&replacement), None);
    // One batch both decides the request and brings a new one under its number.
    let replaced = vec![Record::Approval(Box::new(replacement))];
    accept(&mut writes, id, replaced.clone());
    assert_eq!(pending_after(&mut writes, replaced), 0);
}
