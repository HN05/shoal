use super::*;
use crate::{
    stand_in::{self, StandIn},
    test_support::answering,
};
use shoal_daemon_base::alerts::{Kept, numbering};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::MarkedAlert,
    hub::alerts::{AlertCopies, AlertMarks, AlertNumbering, AlertRenumbering},
};
use tokio::sync::mpsc;

#[tokio::test(start_paused = true)]
async fn a_reply_reports_renumbering_and_marks_then_a_retry_replaces_the_snapshot() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    hub.store
        .write(|tx| {
            Kept::seeded(1, SpaceId::ROOT, "one").seed(tx);
            Kept::seeded(2, SpaceId::ROOT, "two").seed(tx);
            Ok(())
        })
        .await?;
    let (send, mut reports) = mpsc::unbounded_channel();
    let link = answering(move |call| {
        let Call::ReportAlerts { report } = call else {
            panic!("{call:?}")
        };
        let reply = if report.unconfirmed.is_empty() {
            Reply::Left
        } else {
            Reply::AlertsReported(AlertNumbering {
                confirmed: vec![2],
                renumbered: vec![AlertRenumbering { from: 1, to: 7 }],
                marked: AlertMarks {
                    read: vec![MarkedAlert { id: 2, seq: 2 }],
                    deleted: vec![],
                },
                spares: vec![3],
            })
        };
        send.send(report).unwrap();
        reply
    });
    let daemon = StandIn::default();
    let check = async {
        let first = reports.recv().await.unwrap();
        assert_eq!(first.unconfirmed, [1, 2]);
        assert!(
            matches!(first.users, Some(UsersAlerts::Whole(_))),
            "{first:?}"
        );
        let second = reports.recv().await.unwrap();
        assert_eq!(second.held, [7]);
        assert_eq!(second.spares, [3]);
        let Some(UsersAlerts::Changes { changed, removed }) = second.users else {
            panic!("{second:?}")
        };
        assert_eq!(removed, [1]);
        assert_eq!(
            changed.iter().map(|a| (a.id, a.read)).collect::<Vec<_>>(),
            [(2, true), (7, false)]
        );
        let retry = reports.recv().await.unwrap();
        assert_eq!(retry.users, Some(UsersAlerts::Whole(changed)));
    };
    tokio::select! {
        never = hub.keep_reporting_alerts(&daemon, &link.opener) => match never {},
        () = check => {}
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn the_local_sink_applies_a_delta_after_the_first_report() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    let sink = Sink::Hub(hub.own_member().await?);
    let mut changes = hub.alert_changes.follow();
    hub.store
        .write(|tx| {
            Kept::seeded(1, SpaceId::ROOT, "one").seed(tx);
            Ok(())
        })
        .await?;
    let daemon = StandIn::default();
    let check = async {
        let first = changes.recv().await?;
        assert!(matches!(first, AlertCopies::Changed { .. }), "{first:?}");
        hub.notifications.clear().await?;
        let delta = changes.recv().await?;
        let AlertCopies::Changed { removed, .. } = delta else {
            panic!("{delta:?}")
        };
        assert_eq!(removed, [1]);
        anyhow::Ok(())
    };
    tokio::select! {
        done = hub.report_alerts(&daemon, &sink) => panic!("{done:?}"),
        result = check => result
    }
}

#[tokio::test(start_paused = true)]
async fn the_reporting_window_combines_changes_and_keeps_a_spare_used_during_a_call() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    let sink = Sink::Hub(hub.own_member().await?);
    hub.store
        .write(|tx| {
            numbering::keep_spares(tx, &[1, 2]);
            Ok(())
        })
        .await?;
    let mut stored = sink.watch_alerts(&hub.store);
    let mut snapshot = Snapshot::read(&hub.store.state(), "desk".into());
    hub.store
        .write(|tx| {
            assert_eq!(numbering::next(tx)?, Some(1));
            Ok(())
        })
        .await?;
    let first = stored.drain().unwrap();
    let answer = AlertNumbering {
        spares: vec![1, 2, 3],
        ..Default::default()
    };
    hub.take_alert_numbering(&StandIn::default(), snapshot.numbers(), answer.clone())
        .await?;
    snapshot.acknowledge(&answer);
    assert!(!snapshot.acknowledged(&hub.store.state(), &first));
    let before = Instant::now();
    let changes = settled(&mut stored, first).await;
    assert_eq!(before.elapsed(), SETTLE);
    snapshot.update(&hub.store.state(), "desk".into(), changes);
    assert_eq!(snapshot.numbers().spares, [2, 3]);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_spare_refill_waits_for_the_quiet_report() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    let sink = Sink::Hub(hub.own_member().await?);
    let mut watch = sink.watch_alerts(&hub.store);
    let mut snapshot = hub.first_alert_report(&StandIn::default(), &sink).await?;
    let deadline = Instant::now() + QUIET;
    let changes = snapshot.next(&hub.store, &mut watch, deadline).await;
    assert!(Instant::now() >= deadline, "{deadline:?}");
    let state = hub.store.state();
    let delta = snapshot.delta(&state, sink.file_owner(&state), changes, true);
    assert_eq!(
        delta,
        Some(UsersAlerts::Changes {
            changed: vec![],
            removed: vec![]
        })
    );
    Ok(())
}
