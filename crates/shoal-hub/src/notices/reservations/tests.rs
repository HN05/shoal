use super::*;
use crate::{
    notices::{continue_sequence, record, sequence, take_thread_change},
    stand_in::{self, StandIn},
    test_support,
};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    link::{Call, Reply},
    notices::{CompletionNotice, Notice, ThreadChange},
};
use std::sync::{Arc, Mutex};

fn notice(change: ThreadChange) -> Notice {
    Notice::Threads {
        opener: SpaceId::from("chat"),
        order: None,
        change,
    }
}

fn capture(sent: Arc<Mutex<Vec<(u64, ThreadChange)>>>) -> impl Fn(Call) -> Reply + Send + Sync {
    move |call| {
        let Call::SubmitNotice {
            number: Some(_),
            notice:
                Notice::Threads {
                    order: Some(order),
                    change,
                    ..
                },
            ..
        } = call
        else {
            panic!("{call:?}")
        };
        sent.lock().unwrap().push((order, change));
        Reply::Delivered
    }
}

#[tokio::test]
async fn a_source_confirmed_after_export_keeps_its_completion_before_the_importers_undo()
-> Result<()> {
    transfer(true).await
}

#[tokio::test]
async fn an_importer_reserves_its_predecessors_order_before_the_source_reconnects() -> Result<()> {
    transfer(false).await
}

async fn transfer(source_first: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let server = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let next = stand_in::hub(&other, Default::default()).await;
    let hub = stand_in::hub(&server, Default::default()).await;
    let daemon = StandIn::default();
    hub.own_member().await?;
    hub.store
        .write(|tx| {
            super::super::observe(tx, 10);
            test_support::record_machine(
                tx,
                "desk",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )?;
            test_support::record_machine(
                tx,
                "laptop",
                "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
            )
        })
        .await?;
    let desk = MemberId::from("desk");
    let laptop = MemberId::from("laptop");
    let sent = Arc::new(Mutex::new(Vec::new()));
    let _desk = test_support::join_stand_in(&source, "desk", capture(sent.clone())).await;
    let _laptop = test_support::join_stand_in(&next, "laptop", capture(sent.clone())).await;
    let opener = SpaceId::from("chat");
    source.defer_restore_claim(opener.clone()).await?;
    let exported = source
        .store
        .write(|tx| {
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            Ok(sequence(&tx.state(), &SpaceId::from("chat")))
        })
        .await?;
    assert_eq!(exported.completion, Some(CompletionNotice::Completed(2)));
    let confirm = || test_support::report_restores(&hub, &daemon, &source, &desk);
    if source_first {
        confirm().await?;
    }
    next.store
        .write(move |tx| {
            continue_sequence(tx, &SpaceId::from("chat"), exported)?;
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            record(tx, false, notice(ThreadChange::Undone))?;
            Ok(())
        })
        .await?;
    next.send_outbox(&daemon).await;
    assert!(sent.lock().unwrap().is_empty());
    report_import(&hub, &daemon, &next, &laptop).await?;
    if !source_first {
        confirm().await?;
        assert!(crate::pending_restores::pending(
            &source.store.state(),
            &opener
        ));
    }
    source.send_outbox(&daemon).await;
    next.send_outbox(&daemon).await;
    let changes = sent.lock().unwrap().clone();
    assert_eq!(
        changes,
        [
            (11, ThreadChange::Restored),
            (12, ThreadChange::Completed),
            (13, ThreadChange::Restored),
            (14, ThreadChange::Completed),
            (15, ThreadChange::Undone),
        ]
    );
    hub.store
        .write(move |tx| {
            for (number, change) in changes {
                assert!(
                    take_thread_change(tx, &opener, number, change),
                    "{number} {change:?}"
                );
            }
            assert!(!take_thread_change(
                tx,
                &opener,
                12,
                ThreadChange::Completed
            ));
            assert_eq!(
                sequence(&tx.state(), &opener).completion,
                Some(CompletionNotice::Undone(15))
            );
            Ok(())
        })
        .await
}

async fn report_import(
    hub: &crate::Hub,
    daemon: &StandIn,
    next: &crate::Hub,
    laptop: &MemberId,
) -> Result<()> {
    let listing = serde_json::from_value(serde_json::json!({
        "id": "chat", "name": "imported", "number": 1,
        "parent": SpaceId::ROOT, "status": "working"
    }))?;
    let held = crate::directory::Held {
        deferred: pending(&next.store.state()),
        ..Default::default()
    };
    let report = shoal_protocol::hub::directory::Report::Whole(vec![listing]);
    let floor = super::super::floor(&next.store.state());
    let numbering = hub
        .record_report(daemon, (laptop, report, floor), (held, None), None)
        .await?;
    next.acknowledge_restores(
        numbering.accepted_restores,
        numbering.notice_floor,
        numbering.reservations,
    )
    .await
}

#[test]
fn a_refused_claim_cannot_reserve_new_changes() -> Result<()> {
    let mut db = test_support::with_machines(&["desk"]);
    let tx = test_support::write(&mut db)?;
    let space = SpaceId::from("chat");
    let id = NoticeId {
        sender: MemberId::from("desk"),
        number: 1,
    };
    let pending = Deferred::from([(space.clone(), vec![id])]);
    let orders = for_report(&tx, pending, &[space], &[])?;
    assert_eq!(orders, Reservations::new());
    assert_eq!(super::super::floor(&tx.state()), 0);
    Ok(())
}
