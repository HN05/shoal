use shoal_core::test_support::stalls::guard;
use std::sync::{Arc, Mutex};

use super::*;
use crate::{
    stand_in::{self, StandIn},
    telling::tests::told,
    test_support,
};
use shoal_core::config::Config;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::notices::{
    CompletionNotice, Fallback, HandBack, NoticeSequence, ThreadChange,
};

fn event() -> Notice {
    let mut told = told(&[]);
    told.above = SpaceId::root();
    Notice::Event {
        told,
        fallback: Fallback::Log,
    }
}

fn change(change: ThreadChange) -> Notice {
    Notice::Threads {
        order: None,
        opener: SpaceId::from("removed"),
        change,
    }
}

fn hub_config() -> Config {
    Config::from_toml("[machine.hub]\nenabled=true").unwrap()
}

#[tokio::test]
async fn standalone_and_rolled_back_writes_leave_no_pending_notice() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let wake = hub.store.write(|tx| record(tx, false, event())).await?;
    assert_eq!(wake, None);
    let aborted: Result<()> = hub
        .store
        .write(|tx| {
            assert_eq!(record(tx, true, event())?, Some(Wake::HubOutbox));
            assert_eq!(test_support::outbox_len(&tx.state()), 1);
            anyhow::bail!("abort")
        })
        .await;
    assert!(aborted.is_err(), "{aborted:?}");
    assert_eq!(test_support::outbox_len(&hub.store.state()), 0);
    assert!(
        hub.store
            .state()
            .all::<history::HistoryKind>()
            .next()
            .is_none()
    );
    tokio::select! {
        biased;
        () = hub.signals.hub_outbox_woken() => panic!("a rolled back transaction woke the outbox"),
        () = std::future::ready(()) => {}
    }
    Ok(())
}

#[tokio::test]
async fn a_package_cannot_claim_a_completion_after_its_last_notice() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let invalid = NoticeSequence {
        deferred: Vec::new(),
        issued: 1,
        completion: Some(CompletionNotice::Completed(2)),
    };
    let result = hub
        .store
        .write(move |tx| continue_sequence(tx, false, &SpaceId::from("moved"), invalid))
        .await;
    assert!(result.is_err(), "{result:?}");
    Ok(())
}

#[tokio::test]
async fn standalone_completion_after_import_prevents_a_delayed_undo_after_joining() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let wake = hub
        .store
        .write(|tx| {
            let opener = SpaceId::from("removed");
            let previous = NoticeSequence {
                deferred: Vec::new(),
                issued: 2,
                completion: Some(CompletionNotice::Undone(2)),
            };
            continue_sequence(tx, false, &opener, previous.clone())?;
            assert_eq!(sequence(&tx.state(), &opener), previous);
            record(tx, false, change(ThreadChange::Completed))
        })
        .await?;
    assert_eq!(wake, None);
    assert_eq!(test_support::outbox_len(&hub.store.state()), 0);
    assert_eq!(
        sequence(&hub.store.state(), &SpaceId::from("removed")).completion,
        Some(CompletionNotice::Completed(3))
    );
    let _link = test_support::join_stand_in(&hub, "desk", |call| panic!("{call:?}")).await;
    let applied = hub
        .store
        .write(|tx| take_thread_change(tx, &SpaceId::from("removed"), 2, ThreadChange::Undone))
        .await?;
    assert!(!applied);
    Ok(())
}

#[tokio::test]
async fn connected_member_retries_the_same_notice_before_sending_the_next() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let heard = sent.clone();
    let _link = test_support::join_stand_in(&hub, "desk", move |call| {
        let Call::SubmitNotice {
            number: Some(number),
            notice: Notice::Threads { change, .. },
            ..
        } = call
        else {
            panic!("{call:?}");
        };
        let mut heard = heard.lock().unwrap();
        heard.push((number, change));
        match heard.len() {
            1 => Reply::RetryNotice,
            2 => Reply::Failed {
                message: "refused".into(),
            },
            _ => Reply::Delivered,
        }
    })
    .await;
    let close = ThreadChange::Completed;
    let reopen = ThreadChange::Undone;
    let wakes = hub
        .store
        .write(move |tx| {
            let first = record(tx, false, change(close))?.unwrap();
            let second = record(tx, false, change(reopen))?.unwrap();
            Ok(shoal_daemon_base::signals::Wakes::from(first) | second)
        })
        .await?;
    assert_eq!(test_support::outbox_len(&hub.store.state()), 2);
    assert!(sent.lock().unwrap().is_empty());
    hub.signals.wake(wakes);
    let daemon = StandIn::default();
    hub.send_outbox(&daemon).await;
    assert_eq!(test_support::outbox_len(&hub.store.state()), 2);
    hub.send_outbox(&daemon).await;
    assert_eq!(test_support::outbox_len(&hub.store.state()), 0);
    assert_eq!(*sent.lock().unwrap(), [(1, close), (1, close), (2, reopen)]);
    Ok(())
}

#[tokio::test]
async fn a_hub_recovers_its_own_notice_without_a_wake_or_an_acknowledgement() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let wake = hub.store.write(|tx| record(tx, true, event())).await?;
    assert_eq!(wake, Some(Wake::HubOutbox));
    hub.store.shutdown().await;
    drop(hub);

    let hub = stand_in::hub(&root, hub_config()).await;
    let daemon = StandIn::default()
        .without_spaces()
        .telling_user(&hub.notifications);
    hub.send_outbox(&daemon).await;
    let held = test_support::held_calls(&hub.store.state());
    let [(_, call @ Call::DeliverNotice { id, notice })] = held.as_slice() else {
        panic!("{held:?}");
    };
    hub.answer_hub_call(&daemon, call.clone()).await?;
    hub.accept_notice(id.clone(), notice.clone()).await?;
    assert_eq!(test_support::held_calls(&hub.store.state()).len(), 1);
    hub.deliver_held_here(&daemon).await;
    assert!(test_support::held_calls(&hub.store.state()).is_empty());
    assert_eq!(hub.notifications.list(false, 10).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn enabling_the_hub_resumes_local_deliveries_without_a_new_notice() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let daemon = StandIn::default()
        .without_spaces()
        .telling_user(&hub.notifications);
    hub.store.write(|tx| record(tx, true, event())).await?;
    hub.send_outbox(&daemon).await;
    assert_eq!(test_support::held_calls(&hub.store.state()).len(), 1);
    hub.config.publish(Config::default());
    let worker = hub.keep_delivering_here(&daemon);
    tokio::pin!(worker);
    tokio::select! {
        biased;
        () = &mut worker => panic!("local delivery stopped"),
        () = std::future::ready(()) => {}
    }
    let mut stored = hub
        .store
        .watch_records([shoal_store::watches::Interest::all::<crate::queue::HeldKind>()]);
    hub.config.publish(hub_config());
    while !test_support::held_calls(&hub.store.state()).is_empty() {
        tokio::select! {
            () = &mut worker => panic!("local delivery stopped"),
            _ = guard("the stored notices' change", stored.changed()) => {},
        }
    }
    assert_eq!(hub.notifications.list(false, 10).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn an_offline_members_outbox_drains_when_the_link_returns() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let joined = test_support::joined("desk", false);
    hub.store
        .write(move |tx| {
            membership::save(tx, &joined)?;
            record(tx, false, event())
        })
        .await?;
    let daemon = StandIn::default();
    hub.send_outbox(&daemon).await;
    assert_eq!(test_support::outbox_len(&hub.store.state()), 1);
    let link = test_support::answering(|_| Reply::Delivered);
    test_support::serve_welcomed(&hub, link.opener.clone()).await;
    hub.signals.hub_outbox_woken().await;
    hub.send_outbox(&daemon).await;
    assert_eq!(test_support::outbox_len(&hub.store.state()), 0);
    Ok(())
}

#[tokio::test]
async fn a_lost_submission_reply_cannot_queue_an_old_close_after_a_reopen() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let sender = hub.own_member().await?;
    hub.store
        .write(|tx| {
            test_support::record_machine(tx, "desk", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
        })
        .await?;
    let id = |number| NoticeId {
        sender: sender.clone(),
        number,
    };
    let close = change(ThreadChange::Completed);
    let reopen = change(ThreadChange::Undone);
    hub.accept_notice(id(1), close.clone()).await?;
    hub.accept_notice(id(2), reopen).await?;
    hub.accept_notice(id(1), close).await?;
    let held = test_support::held_calls(&hub.store.state());
    let numbers = held
        .into_iter()
        .map(|(member, call)| {
            assert_eq!(member, MemberId::from("desk".to_owned()));
            let Call::DeliverNotice { id, .. } = call else {
                panic!("{call:?}")
            };
            id.number
        })
        .collect::<Vec<_>>();
    assert_eq!(numbers, [1, 2]);
    Ok(())
}

#[tokio::test]
async fn a_former_hubs_pending_notice_does_not_block_its_new_membership() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    hub.store.write(|tx| record(tx, true, event())).await?;
    hub.config.publish(Config::default());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let heard = sent.clone();
    let _link = test_support::join_stand_in(&hub, "desk", move |call| {
        heard.lock().unwrap().push(call);
        Reply::Delivered
    })
    .await;
    hub.store.write(|tx| record(tx, false, event())).await?;
    hub.send_outbox(&StandIn::default()).await;
    let sent = sent.lock().unwrap();
    assert!(
        matches!(
            sent.as_slice(),
            [Call::SubmitNotice {
                member: Some(_),
                number: Some(2),
                ..
            }]
        ),
        "{sent:?}"
    );
    let local = outbox::first_outbox(&hub.store.state(), true);
    assert!(
        matches!(
            local,
            Some((
                _,
                Ok(Call::SubmitNotice {
                    member: None,
                    number: Some(1),
                    ..
                })
            ))
        ),
        "{local:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_member_cannot_put_a_thread_change_after_its_delivery_sequence() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let sender = MemberId::from("desk");
    let notice = Notice::Threads {
        opener: SpaceId::from("removed"),
        order: Some(5),
        change: ThreadChange::Undone,
    };
    let result = hub
        .submit_notice(&sender, Some(sender.clone()), 4, notice)
        .await;
    assert!(result.is_err(), "{result:?}");
    Ok(())
}

#[tokio::test]
async fn a_member_cannot_submit_an_out_of_range_sequence() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let sender = MemberId::from("desk");
    let result = hub
        .submit_notice(
            &sender,
            Some(sender.clone()),
            u64::MAX,
            change(ThreadChange::Completed),
        )
        .await;
    assert!(result.is_err(), "{result:?}");
    Ok(())
}

#[tokio::test]
async fn an_offline_restore_numbers_its_changes_once_after_the_hub_confirms_ownership() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Config::default()).await;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let heard = sent.clone();
    let _link = test_support::join_stand_in(&hub, "desk", move |call| {
        let Call::SubmitNotice {
            number: Some(number),
            notice: Notice::Threads { change, .. },
            ..
        } = call
        else {
            panic!("{call:?}");
        };
        let mut heard = heard.lock().unwrap();
        heard.push((number, change));
        if heard.len() == 1 {
            Reply::RetryNotice
        } else {
            Reply::Delivered
        }
    })
    .await;
    let opener = SpaceId::from("removed");
    hub.defer_restore_claim(opener.clone()).await?;
    hub.store
        .write(|tx| {
            let opener = SpaceId::from("removed");
            record(tx, false, change(ThreadChange::Restored))?;
            let removed = ThreadChange::Removed { completion: None };
            assert!(take_thread_change(tx, &opener, 10, removed).is_err());
            record(tx, false, change(ThreadChange::Undone))?;
            assert!(take_thread_change(tx, &opener, 9, ThreadChange::Completed).is_err());
            let completion = sequence(&tx.state(), &opener).completion;
            record(tx, false, change(ThreadChange::Removed { completion }))?;
            Ok(())
        })
        .await?;
    let daemon = StandIn::default();
    hub.send_outbox(&daemon).await;
    assert!(sent.lock().unwrap().is_empty());
    let pending = reservations::pending(&hub.store.state());
    let assigned = hub
        .store
        .write(move |tx| {
            observe(tx, 10);
            reservations::for_report(tx, pending, &[], &[])
        })
        .await?;
    hub.acknowledge_restores(vec![opener.clone()], 13, assigned.clone())
        .await?;
    hub.send_outbox(&daemon).await;
    hub.acknowledge_restores(vec![opener], 20, assigned).await?;
    hub.send_outbox(&daemon).await;
    let removal = ThreadChange::Removed {
        completion: Some(CompletionNotice::Undone(12)),
    };
    assert_eq!(
        *sent.lock().unwrap(),
        [
            (14, ThreadChange::Restored),
            (14, ThreadChange::Restored),
            (15, ThreadChange::Undone),
            (16, removal),
        ]
    );
    Ok(())
}

#[test]
fn only_a_conflicting_local_decision_can_be_superseded_by_a_return() {
    let done = Some(CompletionNotice::Completed(20));
    let undo = Some(CompletionNotice::Undone(13));
    assert!(sequence::superseded(20, done, undo));
    assert!(sequence::superseded(
        20,
        done,
        Some(CompletionNotice::Undone(20))
    ));
    assert!(!sequence::superseded(20, done, done));
    assert!(!sequence::superseded(19, done, undo));
    assert!(!sequence::superseded(0, done, undo));
    assert!(!sequence::superseded(13, undo, done));
    assert!(!sequence::superseded(0, None, None));
}

#[test]
fn returning_without_a_completion_reopens_a_divergent_close_once() -> Result<()> {
    let mut db = test_support::with_machines(&[]);
    let tx = test_support::write(&mut db)?;
    let opener = SpaceId::from("removed");
    record(&tx, false, change(ThreadChange::Completed))?;
    continue_sequence(&tx, false, &opener, NoticeSequence::default())?;
    assert_eq!(sequence(&tx.state(), &opener).completion, None);
    assert_eq!(
        take_carried_completion(&tx, &opener),
        Some(ThreadChange::Undone)
    );
    assert_eq!(take_carried_completion(&tx, &opener), None);
    assert_eq!(floor(&tx.state()), 1);
    Ok(())
}

fn hand_back() -> HandBack {
    HandBack {
        approval: "request".into(),
        decider: SpaceId::from("nowhere"),
    }
}

#[tokio::test]
async fn an_announcement_no_machine_takes_comes_back_to_give_its_request_back() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, hub_config()).await;
    let approvals = stand_in::approvals::HandingBack::default();
    *approvals.failing.lock().unwrap() = true;
    let daemon = StandIn::default()
        .without_spaces()
        .handing_back(approvals.clone());
    let mut told = told(&[]);
    told.above = hand_back().decider;
    let announcement = Notice::Event {
        told,
        fallback: Fallback::HandBack(Box::new(hand_back())),
    };
    hub.store.write(|tx| record(tx, true, announcement)).await?;
    hub.send_outbox(&daemon).await;
    hub.deliver_held_here(&daemon).await;
    assert_eq!(test_support::held_calls(&hub.store.state()).len(), 1);
    *approvals.failing.lock().unwrap() = false;
    hub.deliver_held_here(&daemon).await;
    assert!(test_support::held_calls(&hub.store.state()).is_empty());
    assert_eq!(*approvals.handed.lock().unwrap(), [hand_back()]);
    Ok(())
}
