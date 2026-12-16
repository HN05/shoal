use super::*;
use crate::{stand_in, telling::tests::told, test_support};
use shoal_core::config::Config;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::Fallback;

fn event() -> Notice {
    let mut told = told(&[]);
    told.above = SpaceId::root();
    Notice::Event {
        told,
        fallback: Fallback::Log,
    }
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
            .all::<cursor::CursorKind>()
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
