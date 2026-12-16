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
