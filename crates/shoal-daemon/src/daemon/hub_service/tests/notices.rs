use anyhow::Result;
use shoal_hub::test_support::{deliver, held_calls, outbox_len, send_outbox};
use shoal_protocol::{
    assignments::Done,
    hub::link::Reply,
    item_numbers::ItemNumber,
    space_names::SpaceSelector,
    threads::{CloseCause, Outcome, ThreadNumber},
};

use crate::daemon::{
    scope::Caller,
    test_support::{away_on_offline_machine, chat, manager},
    workspace_files::Attacher,
};
use crate::removal::{InspectionPolicy, UnsavedWork};

#[tokio::test]
async fn removal_and_restore_follow_queued_completion_changes_despite_replays() -> Result<()> {
    let (_home, origin) = manager().await;
    let (_away, receiver) = manager().await;
    let writer = chat(&origin, "writer", "chat", None, None).await;
    away_on_offline_machine(&origin, None).await;
    let selector = SpaceSelector::id(&writer.id);
    let number = receiver
        .store
        .write(move |tx| {
            let space = shoal_store::test_support::seeds::chat(tx, &writer)?;
            let number = ItemNumber { space, item: 1 };
            shoal_coordination::test_support::thread(tx, &writer.id, number)?;
            Ok(ThreadNumber::Full(number))
        })
        .await?;

    origin
        .spaces
        .mark_space_done(&*origin, &selector, Done::default(), &Attacher::User)
        .await?;
    origin.spaces.undo_space_done(&*origin, &selector).await?;
    let refused = origin.spaces.undo_space_done(&*origin, &selector).await;
    assert!(refused.is_err(), "{refused:?}");
    origin
        .spaces
        .remove_selected(
            &*origin,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    assert_eq!(outbox_len(&origin.store.state()), 3);
    send_outbox(&origin.hub, &*origin).await;
    assert_eq!(outbox_len(&origin.store.state()), 0);
    let held = held_calls(&origin.store.state());
    let [(_, close), (_, reopen), (_, removal)] = held.as_slice() else {
        panic!("{held:?}");
    };
    let thread = || {
        receiver
            .coordination
            .thread(&*receiver, Caller::root(), number)
    };
    for (call, cause) in [
        (close, Some(CloseCause::Completion)),
        (reopen, None),
        (close, None),
        (removal, Some(CloseCause::Removal)),
        (reopen, Some(CloseCause::Removal)),
    ] {
        let reply = deliver(&receiver.hub, &*receiver, call.clone()).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        let outcome = thread().await?.resolution.map(|record| record.outcome);
        assert_eq!(outcome, cause.map(|cause| Outcome::Closed { cause }));
    }
    origin
        .spaces
        .restore_space(&*origin, &selector, None, Caller::root())
        .await?;
    send_outbox(&origin.hub, &*origin).await;
    let restored = held_calls(&origin.store.state());
    let [_, _, _, (_, restore)] = restored.as_slice() else {
        panic!("{restored:?}");
    };
    for call in [restore, removal] {
        let reply = deliver(&receiver.hub, &*receiver, call.clone()).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        assert_eq!(thread().await?.resolution, None);
    }
    Ok(())
}

#[tokio::test]
async fn a_removal_retries_when_an_import_has_not_confirmed_its_completion() -> Result<()> {
    use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
    use shoal_protocol::hub::{
        link::Call,
        notices::{CompletionNotice, Notice, NoticeId, NoticeSequence, ThreadChange},
    };
    let (_home, receiver) = manager().await;
    let opener = SpaceId::from("writer");
    let sender = MemberId::from("desk");
    let removal = Call::DeliverNotice {
        id: NoticeId {
            sender: sender.clone(),
            number: 5,
        },
        notice: Notice::Threads {
            opener: opener.clone(),
            order: None,
            change: ThreadChange::Removed {
                completion: Some(CompletionNotice::Undone(4)),
            },
        },
    };
    let imported = NoticeSequence {
        issued: 1,
        completion: Some(CompletionNotice::Completed(1)),
        deferred: vec![NoticeId { sender, number: 1 }],
    };
    let pending = imported.clone();
    receiver
        .store
        .write(move |tx| {
            shoal_hub::notices::continue_sequence(tx, false, &SpaceId::from("writer"), pending)
        })
        .await?;
    let reply = deliver(&receiver.hub, &*receiver, removal).await?;
    assert!(matches!(reply, Reply::RetryNotice), "{reply:?}");
    assert_eq!(
        shoal_hub::notices::sequence(&receiver.store.state(), &opener),
        imported
    );
    Ok(())
}

#[tokio::test]
async fn an_alert_sent_up_to_another_machine_waits_in_the_outbox_and_goes_once() -> Result<()> {
    use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
    use shoal_daemon_base::notifications::Source;
    use shoal_protocol::files::{KeptCopy, SentFile};
    use shoal_protocol::hub::{link::Call, notices::Notice};
    let (_home, origin) = manager().await;
    away_on_offline_machine(&origin, None).await;
    let away = shoal_ids::space_ids::SpaceId::from("away".to_owned());
    let writer = chat(&origin, "writer", "chat", None, None).await;
    let (child, parent) = (writer.id.clone(), away.clone());
    (origin.store)
        .write(move |tx| shoal_store::test_support::seeds::parent(tx, &child, &parent))
        .await?;
    let row = serde_json::json!({
        "id": 7, "space_id": writer.id, "parent_id": writer.id, "path": "/shoal/notes.md",
        "attached_by": {"kind": "user"}, "space": writer.name, "source": "alert",
        "name": "notes.md", "bytes": 1, "created_at": 1,
    });
    (origin.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::attached_file(tx, serde_json::from_value(row)?);
            Ok(())
        })
        .await?;
    let file = SentFile {
        id: 7,
        space: writer.id.clone(),
        name: "notes.md".into(),
        title: None,
        copy: KeptCopy::Here {
            path: "/shoal/notes.md".into(),
        },
    };
    let about = About::space(&writer.name, &writer.id);
    let alert = NewAlert::shoal(AlertKind::SpaceDone, about, "writer: done".into())
        .with_files(std::slice::from_ref(&file));
    let sent = (origin.coordination)
        .send_up_alert(&*origin, alert, true, Source::Daemon)
        .await?;
    assert!(sent.passed_up && sent.alerts.is_empty(), "{sent:?}");
    assert_eq!(outbox_len(&origin.store.state()), 1);
    send_outbox(&origin.hub, &*origin).await;
    send_outbox(&origin.hub, &*origin).await;
    let held = held_calls(&origin.store.state());
    let [
        (
            member,
            Call::DeliverNotice {
                notice: Notice::Event { told, .. },
                ..
            },
        ),
    ] = held.as_slice()
    else {
        panic!("{held:?}");
    };
    assert_eq!(member.as_str(), "desk");
    assert_eq!(told.above, away);
    let names: Vec<_> = (told.record.files().iter())
        .map(|file| &file.name)
        .collect();
    assert_eq!(names, ["notes.md"]);
    Ok(())
}
