use super::*;
use crate::alerts::RETAINED;

/// Tells nobody: these tests' alerts name no space, so none goes up.
struct Nobody;

impl Coordinators for Nobody {
    fn tell<'a>(
        &'a self,
        _alert: NewAlert,
        _for_user: bool,
        _source: Source,
    ) -> BoxFuture<'a, Result<Sent>> {
        panic!("an alert that names no space goes up")
    }

    fn tell_machine(&self, _alert: NewAlert) -> BoxFuture<'_, Result<Sent>> {
        panic!("news of the machine")
    }
}

/// The notifications of a store in a temporary state directory.
async fn notifications() -> (tempfile::TempDir, Notifications) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();
    (temp, Notifications::new(store))
}

#[tokio::test]
async fn pruning_keeps_unread_and_the_newest_read_notifications() {
    let (_temp, notifications) = notifications().await;
    let notify = |kind, message: String| {
        notifications.notify(&Nobody, NewAlert::shoal(kind, About::default(), message))
    };
    notify(AlertKind::SpaceRemoved, "keep unread".into()).await;
    for i in 0..RETAINED + 5 {
        notify(AlertKind::AgentExited, format!("exit {i}")).await;
    }
    notifications
        .store
        .write(|db| {
            mark_read_where(db, |id| id > 1);
            Ok(())
        })
        .await
        .unwrap();
    notify(AlertKind::AgentExited, "final".into()).await;
    // Read rows beyond the newest RETAINED go; the older unread one stays.
    let all = notifications.list(false, u32::MAX).await.unwrap();
    assert_eq!(all.len(), RETAINED + 1);
    assert_eq!(all[0].message, "keep unread");
    assert_eq!(all[1].message, "exit 6");
    assert_eq!(all.iter().filter(|n| !n.read).count(), 2);
}

#[tokio::test]
async fn pruning_keeps_a_read_alert_that_another_machine_may_have_unread() {
    use crate::alerts::{get, insert, sharing};
    let (_temp, notifications) = notifications().await;
    let read = (notifications.store)
        .write(|tx| {
            let alert = NewAlert::shoal(AlertKind::AgentExited, About::default(), "exit".into());
            let read = [
                insert(tx, None, &alert, false)?,
                insert(tx, None, &alert, false)?,
            ];
            mark_read_where(tx, |_| true);
            let place = get(&tx.state(), read[0]).unwrap().seq;
            sharing::send_to_machine(tx, place, &"laptop".into(), "here:1".into())?;
            for _ in 0..RETAINED {
                insert(tx, None, &alert, false)?;
            }
            assert_eq!(alerts::every(&tx.state()).len(), RETAINED + 1);
            Ok(read)
        })
        .await
        .unwrap();
    let state = notifications.store.state();
    assert_eq!(read.map(|id| get(&state, id).is_some()), [true, false]);
    assert_eq!(alerts::every(&state).len(), RETAINED + 1);
    assert_eq!(alerts::unread_of(&state, None).len(), RETAINED);
}

/// An unread alert to the user that the machine `machine` keeps, recorded
/// at `created_at`.
fn kept_on(machine: &str, id: i64, created_at: i64) -> Alert {
    Alert {
        id,
        seq: id,
        created_at: crate::time::UnixTime::from_seconds(created_at),
        kind: AlertKind::Message,
        sender: shoal_protocol::alerts::Sender::User,
        recipient: None,
        space: None,
        space_id: None,
        number: None,
        message: format!("from {machine}"),
        references: Vec::new(),
        read: false,
        files: Vec::new(),
        machine: Some(shoal_protocol::hub::Machine {
            id: machine.to_owned().into(),
            name: machine.into(),
        }),
    }
}

#[tokio::test]
async fn other_machines_alerts_join_this_machine_s_in_the_order_they_were_recorded() {
    let (_temp, notifications) = notifications().await;
    let message = NewAlert::shoal(AlertKind::Message, About::default(), "here".into());
    notifications.notify(&Nobody, message).await;
    let whole = vec![kept_on("desk", 7, 0), kept_on("desk", 9, i64::MAX / 2)];
    notifications
        .take_copies(AlertCopies::Whole(whole))
        .await
        .unwrap();
    let listed = notifications.list(false, 10).await.unwrap();
    let order: Vec<(Option<String>, i64)> = (listed.iter())
        .map(|alert| (alert.machine.as_ref().map(|m| m.name.clone()), alert.id))
        .collect();
    assert_eq!(
        order,
        [
            (Some("desk".into()), 7),
            (None, 1),
            (Some("desk".into()), 9)
        ]
    );
    assert_eq!(notifications.unread().await.unwrap(), 3);
    // A follow past the desk's 7 and this machine's 1 has only the desk's
    // 9 left, whose number another machine's alerts do not order.
    let after: AlertCursor = "1,desk=7".parse().unwrap();
    let left = notifications.after(&after, 10, None).await.unwrap();
    assert_eq!(left.iter().map(|alert| alert.id).collect::<Vec<_>>(), [9]);
    let dropped = AlertCopies::Dropped {
        machine: "desk".to_owned().into(),
    };
    notifications.take_copies(dropped).await.unwrap();
    assert_eq!(notifications.unread().await.unwrap(), 1);
}

#[tokio::test]
async fn a_follow_cut_short_passes_none_of_a_machine_s_numbers_it_did_not_deliver() {
    let (_temp, notifications) = notifications().await;
    // The desk's 9, renumbered, kept the time it was recorded at, before
    // its 5 and 6.
    let whole = vec![
        kept_on("desk", 9, 0),
        kept_on("desk", 5, 1),
        kept_on("desk", 6, 2),
    ];
    let copies = AlertCopies::Whole(whole);
    notifications.take_copies(copies).await.unwrap();
    let mut cursor = AlertCursor::default();
    let mut delivered = Vec::new();
    loop {
        let batch = notifications.after(&cursor, 1, None).await.unwrap();
        let Some(alert) = batch.first() else { break };
        cursor.deliver(alert);
        delivered.push(alert.id);
    }
    assert_eq!(delivered, [5, 6, 9]);
}

#[tokio::test]
async fn a_delivery_sent_again_after_the_user_read_it_records_nothing() {
    let (_temp, notifications) = notifications().await;
    let alert = NewAlert {
        delivery: Some("issue overlap: user".into()),
        ..NewAlert::shoal(AlertKind::IssueShared, About::default(), "both".into())
    };
    let first = notifications.record_for_user(alert.clone()).await.unwrap();
    (notifications.store)
        .write(|db| {
            mark_read_where(db, |_| true);
            Ok(())
        })
        .await
        .unwrap();

    let again = notifications.record_for_user(alert).await.unwrap();

    assert_eq!(again, first);
    let all = notifications.list(false, u32::MAX).await.unwrap();
    assert_eq!(all.len(), 1);
}

/// Mark read the user's alerts whose numbers `marked` picks.
fn mark_read_where(db: &shoal_store::Write<'_>, marked: impl Fn(i64) -> bool) {
    let state = db.state();
    for kept in crate::alerts::of_recipient(&state, None) {
        if marked(kept.id) {
            kept.to_seed().marked_read().seed(db);
        }
    }
}

#[tokio::test]
async fn a_machine_follow_skips_another_machines_backlog_before_limiting_delivery() {
    use shoal_protocol::hub::Location;
    let (_temp, notifications) = notifications().await;
    let copies = vec![kept_on("desk", 1, 1), kept_on("laptop", 1, 2)];
    notifications
        .take_copies(AlertCopies::Whole(copies))
        .await
        .unwrap();
    let mut cursor = AlertCursor::default();
    let laptop = Location::Other("laptop".into());
    let batch = notifications
        .after(&cursor, 1, Some(&laptop))
        .await
        .unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].machine.as_ref().unwrap().name, "laptop");
    cursor.deliver(&batch[0]);
    let remaining = notifications.after(&cursor, 1, None).await.unwrap();
    assert_eq!(remaining[0].machine.as_ref().unwrap().name, "desk");
}
