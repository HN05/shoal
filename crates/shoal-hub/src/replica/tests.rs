use serde_json::json;
use shoal_protocol::subscriptions::{
    changes::{Change, Changes, Member},
    cursors::LogId,
    records::Record,
};
use shoal_core::test_support::stalls::guard;
use shoal_store::State;

use super::*;
use crate::test_support::{with_machines, write};

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

fn repository(id: &str, name: &str) -> Member {
    let mut repository = shoal_protocol::test_support::repository(id, "/checkouts".as_ref());
    repository.name = Some(name.to_owned());
    Member {
        record: Record::Repository(repository),
        spaces: Vec::new(),
    }
}

fn snapshot(log: &LogId, sequence: i64, members: Vec<Member>) -> Delivery {
    Delivery::Snapshot {
        cursor: Cursor {
            machine: Some(laptop()),
            log: log.clone(),
            sequence: Sequence::new(sequence),
        },
        members,
    }
}

/// Each row of `machine` by ID, with its number and whether it holds a
/// removal.
fn rows_of(state: &State, machine: &MemberId) -> Vec<(String, i64, bool)> {
    (rows::of(state, machine))
        .map(|row| (row.id.clone(), row.sequence.get(), row.removed()))
        .collect()
}

const NOW: UnixTime = UnixTime::from_seconds(100);

#[test]
fn deliveries_number_their_changes_in_the_hub_s_log_and_keep_the_machine_s_cursor() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    let (first, second) = (LogId::generate(), LogId::generate());
    let members = vec![repository("app", "app"), repository("tool", "tool")];
    take_delivery(&tx, snapshot(&first, 3, members), NOW).unwrap();
    let members = vec![repository("app", "app"), repository("tool", "renamed")];
    take_delivery(&tx, snapshot(&second, 1, members), NOW).unwrap();
    let state = tx.state();
    assert_eq!(
        rows_of(&state, &laptop()),
        [("app".to_owned(), 1, false), ("tool".to_owned(), 2, false)]
    );
    assert_eq!(rows::log(&state).unwrap().1, Sequence::new(2));
    let source = rows::source(&state, &laptop()).unwrap();
    assert_eq!(source.pushed().unwrap().log, second);
}

#[test]
fn a_hub_log_another_release_wrote_gives_way_to_a_new_one_that_keeps_counting() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    tx.put(
        &rows::LogWriter::new(),
        rows::StoredLog {
            log: serde_json::from_value(json!("old")).unwrap(),
            release: "0.1.0".to_owned(),
            through: Sequence::new(7),
        },
    );
    let delivery = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    take_delivery(&tx, delivery, NOW).unwrap();
    let state = tx.state();
    let (log, through) = rows::log(&state).unwrap();
    assert_ne!(serde_json::to_value(&log).unwrap(), json!("old"));
    assert_eq!(through, Sequence::new(8));
}

#[test]
fn expiry_forgets_old_removals_and_the_numbers_through_which_it_did() {
    let mut db = with_machines(&["laptop"]);
    let tx = write(&mut db).unwrap();
    let log = LogId::generate();
    let members = vec![repository("app", "app"), repository("tool", "tool")];
    take_delivery(&tx, snapshot(&log, 1, members), NOW).unwrap();
    let delivery = snapshot(&log, 2, vec![repository("app", "app")]);
    take_delivery(&tx, delivery, NOW).unwrap();
    expire_removals(&tx, NOW + expiry::REMOVALS_KEPT).unwrap();
    let state = tx.state();
    assert_eq!(rows_of(&state, &laptop()), [("app".to_owned(), 1, false)]);
    let source = rows::source(&state, &laptop()).unwrap();
    assert_eq!(source.expired_through, Sequence::new(2));
}

#[test]
fn a_machine_that_leaves_takes_its_rows_and_cursor_along() {
    let mut db = with_machines(&["laptop", "desk"]);
    let tx = write(&mut db).unwrap();
    let delivery = snapshot(&LogId::generate(), 1, vec![repository("app", "app")]);
    take_delivery(&tx, delivery, NOW).unwrap();
    let desk = MemberId::from("desk".to_owned());
    let desks = Delivery::Snapshot {
        cursor: Cursor {
            machine: Some(desk.clone()),
            log: LogId::generate(),
            sequence: Sequence::new(1),
        },
        members: vec![repository("app", "app")],
    };
    take_delivery(&tx, desks, NOW).unwrap();
    forget(&tx, &laptop());
    let state = tx.state();
    assert_eq!(rows_of(&state, &laptop()), []);
    assert!(rows::source(&state, &laptop()).is_none());
    assert_eq!(rows_of(&state, &desk), [("app".to_owned(), 2, false)]);
}

/// Wait until the rows of `machine` hold `expected`: each record's ID and
/// whether its row holds a removal.
async fn rows_become(hub: &Hub, machine: &MemberId, expected: &[(&str, bool)]) {
    let expected: Vec<(String, bool)> = (expected.iter())
        .map(|(id, removed)| ((*id).to_owned(), *removed))
        .collect();
    let held = || -> Vec<(String, bool)> {
        (rows_of(&hub.store.state(), machine).into_iter())
            .map(|(id, _, removed)| (id, removed))
            .collect()
    };
    let mut committed = hub.store.watch_log();
    let settled = async {
        while held() != expected {
            committed.changed().await.unwrap();
        }
    };
    guard(format!("the rows to hold {expected:?}"), settled).await;
}

fn send(view: &crate::stand_in::own_records::OwnView, sequence: i64, changes: Vec<Change>) {
    let batch = Changes {
        machine: None,
        sequence: Sequence::new(sequence),
        changes,
    };
    view.changes.send(std::sync::Arc::new(batch)).unwrap();
}

#[tokio::test]
async fn the_hub_copies_its_own_records_and_starts_over_once_its_view_outruns_the_copy() {
    use crate::stand_in::{self, StandIn, own_records::OwnView};

    let root = tempfile::tempdir().unwrap();
    let config = shoal_core::config::Config::from_toml("[machine.hub]\nenabled=true").unwrap();
    let hub = stand_in::hub(&root, config).await;
    let own = hub.own_member().await.unwrap();
    let view = OwnView::new(Sequence::new(2), vec![repository("app", "app")]);
    let daemon = StandIn::default().viewing(view.clone());
    let copying = tokio::spawn({
        let hub = hub.clone();
        async move { hub.keep_own_rows(&daemon).await }
    });
    rows_become(&hub, &own, &[("app", false)]).await;

    send(
        &view,
        2,
        vec![Change::Put(Box::new(repository("old", "old")))],
    );
    send(
        &view,
        3,
        vec![Change::Put(Box::new(repository("tool", "tool")))],
    );
    rows_become(&hub, &own, &[("app", false), ("tool", false)]).await;

    send(&view, 4, Vec::new());
    send(
        &view,
        5,
        vec![Change::Put(Box::new(repository("web", "web")))],
    );
    rows_become(
        &hub,
        &own,
        &[("app", false), ("tool", false), ("web", false)],
    )
    .await;

    let members = vec![repository("tool", "tool"), repository("web", "web")];
    *view.snapshot.lock().unwrap() = (Sequence::new(8), members);
    let app = repository("app", "app").record.key();
    send(&view, 6, vec![Change::Remove(app)]);
    send(&view, 7, Vec::new());
    send(&view, 8, Vec::new());
    rows_become(
        &hub,
        &own,
        &[("app", true), ("tool", false), ("web", false)],
    )
    .await;
    copying.abort();
}
