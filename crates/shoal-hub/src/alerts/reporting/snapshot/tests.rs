use super::*;
use crate::{
    alerts::{numbering::reported, reporting::Sink},
    stand_in,
};
use anyhow::Result;
use shoal_daemon_base::notifications;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Store,
    test_support::{seeds, watches::wait},
};

async fn compare(
    store: &Store,
    snapshot: &mut Snapshot,
    changes: Changes,
    machine: &str,
) -> Result<Vec<i64>> {
    let before = snapshot.users.clone();
    let delta = snapshot.update(&store.state(), machine.to_owned(), changes);
    let (numbers, users) = store
        .read(|read| Ok((reported(read.state()), notifications::kept(read)?)))
        .await?;
    let after: BTreeMap<_, _> = users
        .into_iter()
        .map(|mut alert| {
            alert.files_kept_on(machine);
            (alert.id, alert)
        })
        .collect();
    assert_eq!(snapshot.numbers(), numbers);
    assert_eq!(snapshot.users, after);
    let changed = after
        .values()
        .filter(|alert| before.get(&alert.id) != Some(alert))
        .cloned()
        .collect();
    let removed = before
        .keys()
        .filter(|id| !after.contains_key(id))
        .copied()
        .collect();
    assert_eq!(delta, UsersAlerts::Changes { changed, removed });
    Ok(std::mem::take(&mut snapshot.reads))
}

#[tokio::test]
async fn changed_alerts_and_their_inputs_match_a_full_report() -> Result<()> {
    let root = tempfile::tempdir()?;
    let hub = stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await?;
    let store = &hub.store;
    let mut watch = Sink::Hub(own.clone()).watch_alerts(store);
    let mut snapshot = Snapshot::read(&store.state(), "desk".into());
    let file = store
        .write(|tx| {
            seeds::bare_space(tx, &"chat".into())?;
            Kept::seeded(1, SpaceId::ROOT, "one")
                .attaching(&["/file"])
                .seed(tx);
            Kept::seeded(2, SpaceId::ROOT, "two")
                .sent_by("chat")
                .seed(tx);
            Kept::seeded(3, "chat", "agent").seed(tx);
            seeds::space_file(tx, &"chat".into(), "one", "/file".as_ref())
        })
        .await?;
    assert_eq!(
        compare(store, &mut snapshot, watch.drain().unwrap(), "desk").await?,
        [1, 2, 3]
    );

    let waiting = wait(&mut watch);
    store
        .write(|tx| {
            seeds::removed_files(tx, &"chat".into(), crate::time::UnixTime::EPOCH);
            Ok(())
        })
        .await?;
    assert_eq!(waiting.wakes(), 0);
    store
        .write(move |tx| crate::members::rename(tx, &own, "office"))
        .await?;
    assert_eq!(waiting.wakes(), 1);
    drop(waiting);
    assert_eq!(
        compare(store, &mut snapshot, watch.drain().unwrap(), "office").await?,
        [1]
    );

    store
        .write(move |tx| {
            seeds::forget_file(tx, file);
            numbering::keep_spares(tx, &[2, 4]);
            numbering::await_confirmation(tx, 3);
            Ok(())
        })
        .await?;
    assert_eq!(
        compare(store, &mut snapshot, watch.drain().unwrap(), "office").await?,
        [1]
    );

    store
        .write(|tx| {
            Kept::seeded(1, SpaceId::ROOT, "one").marked_read().seed(tx);
            numbering::confirm(tx, 3);
            Ok(())
        })
        .await?;
    assert_eq!(
        compare(store, &mut snapshot, watch.drain().unwrap(), "office").await?,
        [1]
    );
    store
        .write(|tx| {
            alerts::forget_space(tx, &"chat".into());
            seeds::forget_space(tx, &"chat".into())
        })
        .await?;
    assert_eq!(
        compare(store, &mut snapshot, watch.drain().unwrap(), "office").await?,
        [2, 3]
    );
    store
        .write(|tx| {
            alerts::delete_for(tx, None, [2]);
            for id in 4..520 {
                Kept::seeded(id, SpaceId::ROOT, "more").seed(tx);
            }
            Ok(())
        })
        .await?;
    let overflow = watch.drain().unwrap();
    assert_eq!(overflow, Changes::Rebuild);
    compare(store, &mut snapshot, overflow, "office").await?;
    Ok(())
}
