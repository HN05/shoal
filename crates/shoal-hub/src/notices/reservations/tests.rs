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
    transfer(Reconnect::SourceFirst).await
}

#[tokio::test]
async fn an_importer_reserves_its_predecessors_order_before_the_source_reconnects() -> Result<()> {
    transfer(Reconnect::ImporterFirst).await
}

#[tokio::test]
async fn a_standalone_undo_survives_a_delayed_completion_before_and_after_reporting() -> Result<()>
{
    transfer(Reconnect::JoinAfterUndo).await
}

enum Reconnect {
    SourceFirst,
    ImporterFirst,
    JoinAfterUndo,
}

async fn transfer(reconnect: Reconnect) -> Result<()> {
    let root = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let server = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let next = stand_in::hub(&other, Default::default()).await;
    let hub = stand_in::hub(&server, Default::default()).await;
    let daemon = StandIn::default();
    prepare_hub(&hub).await?;
    let desk = MemberId::from("desk");
    let laptop = MemberId::from("laptop");
    let sent = Arc::new(Mutex::new(Vec::new()));
    let _desk = test_support::join_stand_in(&source, "desk", capture(sent.clone())).await;
    let standalone = matches!(reconnect, Reconnect::JoinAfterUndo);
    let source_first = !matches!(reconnect, Reconnect::ImporterFirst);
    let join = || test_support::join_stand_in(&next, "laptop", capture(sent.clone()));
    let mut link = if standalone { None } else { Some(join().await) };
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
            continue_sequence(tx, false, &SpaceId::from("chat"), exported)?;
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            record(tx, false, notice(ThreadChange::Undone))?;
            Ok(())
        })
        .await?;
    next.send_outbox(&daemon).await;
    assert!(sent.lock().unwrap().is_empty());
    if standalone {
        assert_eq!(test_support::outbox_len(&next.store.state()), 0);
        link = Some(join().await);
        assert!(delayed_close(&next).await.is_err());
    }
    report_import(&hub, &daemon, &next, &laptop).await?;
    if !source_first {
        let undo = notice(ThreadChange::Undone);
        let id = NoticeId {
            sender: laptop,
            number: 15,
        };
        let reply = source.deliver_notice(&daemon, id, undo).await?;
        assert!(matches!(reply, Reply::RetryNotice), "{reply:?}");
        confirm().await?;
        let applied = source
            .store
            .write(|tx| take_thread_change(tx, &SpaceId::from("chat"), 15, ThreadChange::Undone))
            .await?;
        assert!(applied);
        assert!(crate::pending_restores::pending(
            &source.store.state(),
            &opener
        ));
    }
    source.send_outbox(&daemon).await;
    next.send_outbox(&daemon).await;
    drop(link);
    let changes = sent.lock().unwrap().clone();
    if standalone {
        assert_eq!(
            changes,
            [(11, ThreadChange::Restored), (12, ThreadChange::Completed)]
        );
        assert!(!delayed_close(&next).await?);
        let after = sequence(&next.store.state(), &opener);
        assert_eq!(after.completion, Some(CompletionNotice::Undone(15)));
        assert!(after.deferred.is_empty(), "{after:?}");
        return Ok(());
    }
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
                    take_thread_change(tx, &opener, number, change)?,
                    "{number} {change:?}"
                );
            }
            assert!(!take_thread_change(
                tx,
                &opener,
                12,
                ThreadChange::Completed
            )?);
            assert_eq!(
                sequence(&tx.state(), &opener).completion,
                Some(CompletionNotice::Undone(15))
            );
            Ok(())
        })
        .await
}

async fn delayed_close(next: &crate::Hub) -> Result<bool> {
    next.store
        .write(|tx| take_thread_change(tx, &SpaceId::from("chat"), 12, ThreadChange::Completed))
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
        .record_report(
            daemon,
            (laptop, report, floor),
            (held, Default::default()),
            None,
        )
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

#[test]
fn confirming_before_restore_does_not_translate_an_unrelated_removal() -> Result<()> {
    let mut db = test_support::with_machines(&["desk"]);
    let tx = test_support::write(&mut db)?;
    let space = SpaceId::from("chat");
    let removal = ThreadChange::Removed { completion: None };
    assert!(take_thread_change(&tx, &space, 2, removal)?);
    let sender = MemberId::from("desk");
    let exported = shoal_protocol::hub::notices::NoticeSequence {
        issued: 2,
        completion: Some(CompletionNotice::Completed(2)),
        deferred: vec![NoticeId { sender, number: 2 }],
    };
    continue_sequence(&tx, false, &space, exported)?;
    let mut orders = for_report(&tx, pending(&tx.state()), &[], &[])?;
    confirm(&tx, &space, &orders.remove(&space).unwrap())?;
    assert_eq!(
        super::super::take_carried_completion(&tx, &space),
        Some(ThreadChange::Completed)
    );
    assert_eq!(super::super::take_carried_completion(&tx, &space), None);
    Ok(())
}

async fn prepare_hub(hub: &crate::Hub) -> Result<()> {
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
    Ok(())
}

#[tokio::test]
async fn an_undo_after_export_cannot_hold_back_the_reserved_completion() -> Result<()> {
    let root = tempfile::tempdir()?;
    let other = tempfile::tempdir()?;
    let server = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let next = stand_in::hub(&other, Default::default()).await;
    let hub = stand_in::hub(&server, Default::default()).await;
    let daemon = StandIn::default();
    prepare_hub(&hub).await?;
    let desk = MemberId::from("desk");
    let laptop = MemberId::from("laptop");
    let sent = Arc::new(Mutex::new(Vec::new()));
    let _desk = test_support::join_stand_in(&source, "desk", capture(sent.clone())).await;
    let _laptop = test_support::join_stand_in(&next, "laptop", |call| panic!("{call:?}")).await;
    let opener = SpaceId::from("chat");
    source.defer_restore_claim(opener.clone()).await?;
    let exported = source
        .store
        .write(|tx| {
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            let exported = sequence(&tx.state(), &SpaceId::from("chat"));
            record(tx, false, notice(ThreadChange::Undone))?;
            Ok(exported)
        })
        .await?;
    next.store
        .write(move |tx| {
            continue_sequence(tx, false, &SpaceId::from("chat"), exported)?;
            record(tx, false, notice(ThreadChange::Restored))?;
            Ok(())
        })
        .await?;
    report_import(&hub, &daemon, &next, &laptop).await?;
    let confirm = || test_support::report_restores(&hub, &daemon, &source, &desk);
    for _ in 0..2 {
        confirm().await?;
        source.send_outbox(&daemon).await;
        assert_eq!(
            *sent.lock().unwrap(),
            [(11, ThreadChange::Restored), (12, ThreadChange::Completed)]
        );
        assert_eq!(test_support::outbox_len(&source.store.state()), 1);
        let id = NoticeId {
            sender: laptop.clone(),
            number: 13,
        };
        let reply = source
            .deliver_notice(&daemon, id, notice(ThreadChange::Restored))
            .await?;
        assert!(matches!(reply, Reply::RetryNotice), "{reply:?}");
        assert_eq!(
            sequence(&source.store.state(), &opener).completion,
            Some(CompletionNotice::Undone(3))
        );
    }
    test_support::report_restores(&hub, &daemon, &next, &laptop).await?;
    confirm().await?;
    source.send_outbox(&daemon).await;
    let changes = sent.lock().unwrap().clone();
    let [_, _, (order, ThreadChange::Undone)] = changes.as_slice() else {
        panic!("{changes:?}")
    };
    assert!(*order > 13, "{changes:?}");
    assert_eq!(
        sequence(&source.store.state(), &opener).completion,
        Some(CompletionNotice::Undone(*order))
    );
    assert_eq!(test_support::outbox_len(&source.store.state()), 0);
    Ok(())
}

#[tokio::test]
async fn leaving_preserves_the_order_of_an_offline_completion_after_rejoining() -> Result<()> {
    rejoin(false).await
}

#[tokio::test]
async fn revocation_preserves_the_order_of_an_offline_completion_after_rejoining() -> Result<()> {
    rejoin(true).await
}

async fn rejoin(revoked: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let server = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let hub = stand_in::hub(&server, Default::default()).await;
    prepare_hub(&hub).await?;
    let opener = SpaceId::from("chat");
    let before = leave_after_completion(&source, revoked).await?;
    let daemon = StandIn::default();
    source.send_outbox(&daemon).await;
    assert_eq!(test_support::outbox_len(&source.store.state()), 0);
    assert_eq!(sequence(&source.store.state(), &opener), before);
    let _link = test_support::join_stand_in(&source, "laptop", |call| panic!("{call:?}")).await;
    test_support::report_restores(&hub, &daemon, &source, &MemberId::from("laptop")).await?;
    let confirmed = sequence(&source.store.state(), &opener);
    assert!(confirmed.deferred.is_empty(), "{confirmed:?}");
    assert_eq!(confirmed.completion, Some(CompletionNotice::Completed(12)));
    source
        .store
        .write(move |tx| {
            assert!(!take_thread_change(tx, &opener, 11, ThreadChange::Undone)?);
            assert!(take_thread_change(tx, &opener, 13, ThreadChange::Undone)?);
            Ok(())
        })
        .await
}

async fn leave_after_completion(
    source: &crate::Hub,
    revoked: bool,
) -> Result<shoal_protocol::hub::notices::NoticeSequence> {
    let opener = SpaceId::from("chat");
    source.defer_restore_claim(opener.clone()).await?;
    source
        .store
        .write(|tx| {
            crate::membership::save(tx, &test_support::joined("desk", false))?;
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            Ok(())
        })
        .await?;
    let before = sequence(&source.store.state(), &opener);
    if revoked {
        source
            .store
            .write(|tx| crate::membership::revoked(tx, &MemberId::from("desk")))
            .await?;
    } else {
        source.leave_hub().await?;
    }
    Ok(before)
}

#[tokio::test]
async fn enabling_the_hub_before_reporting_orders_an_undo_after_the_offline_completion()
-> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    leave_after_completion(&hub, false).await?;
    prepare_hub(&hub).await?;
    let reporting = pending(&hub.store.state());
    let assigned = hub
        .store
        .write(move |tx| {
            record(tx, true, notice(ThreadChange::Undone))?;
            for_report(tx, reporting, &[], &[])
        })
        .await?;
    let opener = SpaceId::from("chat");
    hub.acknowledge_restores(vec![opener.clone()], 13, assigned)
        .await?;
    let after = sequence(&hub.store.state(), &opener);
    assert!(after.deferred.is_empty(), "{after:?}");
    assert_eq!(after.completion, Some(CompletionNotice::Undone(13)));
    assert!(!delayed_close(&hub).await?);
    Ok(())
}

#[tokio::test]
async fn the_first_hub_removal_carries_the_reserved_completion_number() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    let before = leave_after_completion(&hub, false).await?;
    prepare_hub(&hub).await?;
    hub.store
        .write(move |tx| {
            let removal = ThreadChange::Removed {
                completion: before.completion,
            };
            record(tx, true, notice(removal))?;
            let (_, call) = outbox::first_outbox(&tx.state(), true).unwrap();
            let call = call?;
            let Call::SubmitNotice {
                number: Some(13),
                notice: Notice::Threads { change, .. },
                ..
            } = call
            else {
                panic!("{call:?}");
            };
            assert_eq!(
                change,
                ThreadChange::Removed {
                    completion: Some(CompletionNotice::Completed(12))
                }
            );
            Ok(())
        })
        .await
}

#[test]
fn a_batch_reuses_existing_and_repeated_reservations() -> Result<()> {
    let id = |number| NoticeId {
        sender: MemberId::from("desk"),
        number,
    };
    let pending = vec![(id(1), 7), (id(2), 0), (id(2), 0), (id(3), 0)];
    let refused = plan(10, pending.clone(), true)?;
    assert_eq!(refused.assigned, [(id(1), 7)]);
    assert!(refused.writes.is_empty(), "{:?}", refused.writes);
    assert_eq!(refused.floor, 10);
    let accepted = plan(10, pending, false)?;
    assert_eq!(
        accepted.assigned,
        [(id(1), 7), (id(2), 11), (id(2), 11), (id(3), 12)]
    );
    assert_eq!(accepted.writes, [(id(2), 11), (id(3), 12)]);
    assert_eq!(accepted.floor, 12);
    assert!(plan(u64::MAX, vec![(id(1), 0)], false).is_err());
    Ok(())
}

#[tokio::test]
async fn a_returning_undo_replaces_an_offline_close_even_after_confirmation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let _desk = test_support::join_stand_in(&source, "desk", capture(sent.clone())).await;
    let opener = SpaceId::from("chat");
    source.defer_restore_claim(opener.clone()).await?;
    let stale = source
        .store
        .write(|tx| {
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            Ok(pending(&tx.state()))
        })
        .await?;
    let carried = CompletionNotice::Undone(2);
    source
        .store
        .write(move |tx| {
            let space = SpaceId::from("chat");
            let package = shoal_protocol::hub::notices::NoticeSequence {
                issued: 2,
                completion: Some(carried),
                deferred: Vec::new(),
            };
            continue_sequence(tx, false, &space, package)?;
            assert_eq!(
                crate::notices::take_carried_completion(tx, &space),
                Some(ThreadChange::Undone)
            );
            Ok(())
        })
        .await?;
    let orders = stale[&opener].iter().cloned().zip(9..).collect();
    source
        .acknowledge_restores(
            vec![opener.clone()],
            10,
            BTreeMap::from([(opener.clone(), orders)]),
        )
        .await?;
    source.send_outbox(&StandIn::default()).await;
    assert_eq!(test_support::outbox_len(&source.store.state()), 0);
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(
        sequence(&source.store.state(), &opener).completion,
        Some(carried)
    );
    Ok(())
}

#[tokio::test]
async fn a_returning_package_keeps_one_delivery_for_each_inherited_local_change() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = stand_in::hub(&root, Default::default()).await;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let _desk = test_support::join_stand_in(&source, "desk", capture(sent.clone())).await;
    let opener = SpaceId::from("chat");
    source.defer_restore_claim(opener.clone()).await?;
    let orders = source
        .store
        .write(|tx| {
            let space = SpaceId::from("chat");
            record(tx, false, notice(ThreadChange::Restored))?;
            record(tx, false, notice(ThreadChange::Completed))?;
            let package = sequence(&tx.state(), &space);
            let ids = package.deferred.clone();
            record(tx, false, notice(ThreadChange::Undone))?;
            continue_sequence(tx, false, &space, package)?;
            assert_eq!(pending(&tx.state())[&space], ids);
            assert_eq!(
                crate::notices::take_carried_completion(tx, &space),
                Some(ThreadChange::Completed)
            );
            Ok(ids.into_iter().zip(9..).collect())
        })
        .await?;
    source
        .acknowledge_restores(
            vec![opener.clone()],
            10,
            BTreeMap::from([(opener.clone(), orders)]),
        )
        .await?;
    source.send_outbox(&StandIn::default()).await;
    assert_eq!(
        *sent.lock().unwrap(),
        [(9, ThreadChange::Restored), (10, ThreadChange::Completed)]
    );
    assert_eq!(
        sequence(&source.store.state(), &opener).completion,
        Some(CompletionNotice::Completed(10))
    );
    Ok(())
}
