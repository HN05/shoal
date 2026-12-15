use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Wake, Waker};

use anyhow::Result;
use tempfile::TempDir;

use super::*;
use crate::claims::{ClaimId, ClaimKind, ClaimMode, ClaimsKind, StoredClaim};
use crate::test_kinds::{Host, HostWriter, Hosts, Note, NoteWriter, Notes, SCHEMAS};
use crate::test_support::seeds;
use crate::{Store, Write};

async fn store() -> Result<(TempDir, Store)> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path().join("state.db"), SCHEMAS).await?;
    Ok((dir, store))
}

fn notes(ids: &[&str]) -> Changes {
    Changes::Keys(ids.iter().map(|id| (Notes::NAME, Key::from(*id))).collect())
}

fn put_notes(tx: &Write<'_>, ids: &[&str]) -> Result<()> {
    for id in ids {
        tx.put(&NoteWriter, Note::new(id));
    }
    Ok(())
}

#[derive(Default)]
struct Wakes(AtomicUsize);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn wait(watch: &mut Watch) -> (impl Future<Output = Changes> + '_, Arc<Wakes>) {
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    let mut wait = Box::pin(watch.changed());
    assert_eq!(
        wait.as_mut().poll(&mut Context::from_waker(&waker)),
        std::task::Poll::Pending
    );
    (wait, wakes)
}

#[tokio::test]
async fn a_commit_wakes_only_waiters_for_its_kind_and_keys() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut watches: Vec<_> = (0..1000)
        .map(|id| store.watch_records([Interest::one::<Notes>(Key::new(id.to_string()))]))
        .collect();
    watches.push(store.watch_records([Interest::all::<Hosts>()]));
    watches.push(store.watch_records([Interest::all::<Notes>()]));
    let waits: Vec<_> = watches.iter_mut().map(wait).collect();

    store.write(|tx| put_notes(tx, &["42", "73"])).await?;
    let woken: Vec<_> = waits
        .iter()
        .enumerate()
        .filter_map(|(i, (_, wakes))| (wakes.0.load(Ordering::Relaxed) > 0).then_some(i))
        .collect();
    assert_eq!(woken, [42, 73, 1001]);
    drop(waits);
    assert_eq!(watches[42].drain(), Some(notes(&["42"])));
    assert_eq!(watches[1001].drain(), Some(notes(&["42", "73"])));
    Ok(())
}

#[tokio::test]
async fn rollback_no_op_and_history_leave_the_watch_asleep() -> Result<()> {
    let (_dir, store) = store().await?;
    store.write(|tx| put_notes(tx, &["a"])).await?;
    let mut watch = store.watch_records([Interest::all::<Notes>()]);
    let (waiting, wakes) = wait(&mut watch);
    store
        .write_committing(|tx| put_notes(&tx, &["rolled back"]))
        .await?;
    store
        .write(|tx| {
            put_notes(tx, &["a", "gone"])?;
            tx.remove(&NoteWriter, &Key::from("gone"));
            crate::log::append(
                tx,
                &crate::log::NewEntry {
                    at: shoal_protocol::time::UnixTime::from_seconds(1),
                    space: None,
                    thread: None,
                    change: crate::log::Change::Edit(&"edited"),
                },
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(wakes.0.load(Ordering::Relaxed), 0);
    drop(waiting);
    assert_eq!(watch.drain(), None);
    Ok(())
}

#[tokio::test]
async fn claim_writes_route_only_the_other_records() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut watch = store.watch_records([Interest::all::<ClaimsKind>(), Interest::all::<Notes>()]);
    let id = ClaimId::for_test(1);
    store
        .write_unannounced(move |tx| {
            seeds::claim(
                tx,
                StoredClaim {
                    id,
                    kind: ClaimKind::Registry,
                    mode: ClaimMode::Exclusive,
                    subjects: vec!["repo".into()],
                    daemon_run: "run".into(),
                },
            );
            Ok(())
        })
        .await?;
    assert_eq!(watch.drain(), None);
    store
        .write(move |tx| {
            seeds::release_claim(tx, id);
            put_notes(tx, &["a"])
        })
        .await?;
    assert_eq!(watch.drain(), Some(notes(&["a"])));
    Ok(())
}

#[tokio::test]
async fn a_pass_keeps_its_snapshot_and_the_next_pass_gets_each_changed_key_once() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut watch = store.watch_records([Interest::all::<Notes>()]);
    store.write(|tx| put_notes(tx, &["a"])).await?;
    assert_eq!(watch.changed().await, notes(&["a"]));
    let snapshot = store.state();
    store.write(|tx| put_notes(tx, &["b", "c"])).await?;
    store
        .write(|tx| {
            tx.remove(&NoteWriter, &Key::from("b"));
            put_notes(tx, &["d"])
        })
        .await?;
    assert_eq!(snapshot.all::<Notes>().count(), 1);
    assert_eq!(watch.drain(), Some(notes(&["b", "c", "d"])));
    assert_eq!(watch.drain(), None);
    assert_eq!(store.state().all::<Notes>().count(), 3);
    Ok(())
}

#[tokio::test]
async fn only_the_overflowing_watch_rebuilds_and_it_resumes_after_draining() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut all = store.watch_records([Interest::all::<Notes>()]);
    let mut one = store.watch_records([Interest::one::<Notes>("0".into())]);
    store
        .write(|tx| {
            for id in 0..=MAX_PENDING {
                tx.put(&NoteWriter, Note::new(&id.to_string()));
            }
            Ok(())
        })
        .await?;
    store.write(|tx| put_notes(tx, &["more"])).await?;
    assert_eq!(one.drain(), Some(notes(&["0"])));
    assert_eq!(all.drain(), Some(Changes::Rebuild));
    assert_eq!(store.state().all::<Notes>().count(), MAX_PENDING + 2);
    store.write(|tx| put_notes(tx, &["later"])).await?;
    assert_eq!(all.drain(), Some(notes(&["later"])));
    Ok(())
}

#[test]
fn dropping_a_watch_releases_all_its_registrations() {
    let watchers = Watchers::default();
    let watch = watchers.register([Interest::one::<Notes>("a".into()), Interest::all::<Hosts>()]);
    drop(watch);
    let registry = watchers.0.lock().unwrap();
    assert!(registry.pending.is_empty());
    assert!(registry.index.is_empty());
}

enum NoteHosts {}

impl Route for NoteHosts {
    type Source = Notes;
    type Target = Hosts;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| state.get::<Notes>(key)?.host.as_deref().map(Key::from))
            .collect()
    }
}

fn hosted(host: &str) -> Note {
    Note {
        host: Some(host.into()),
        ..Note::new("note")
    }
}

fn hosts(ids: &[&str]) -> Changes {
    Changes::Keys(ids.iter().map(|id| (Hosts::NAME, Key::from(*id))).collect())
}

#[tokio::test]
async fn a_move_wakes_both_owners_and_a_cascade_wakes_the_last_owner() -> Result<()> {
    let (_dir, store) = store().await?;
    store
        .write(|tx| {
            for id in ["first", "second", "other"] {
                tx.put(&HostWriter, Host { id: id.into() });
            }
            tx.put(&NoteWriter, hosted("first"));
            Ok(())
        })
        .await?;
    let owner = |id: &str| store.watch_records([Interest::one::<NoteHosts>(Key::from(id))]);
    let mut first = owner("first");
    let mut second = owner("second");
    let mut other = owner("other");
    let mut all = store.watch_records([Interest::all::<NoteHosts>()]);
    let mut source = store.watch_records([Interest::one::<Notes>("note".into())]);
    let (waiting, wakes) = wait(&mut other);

    store
        .write(|tx| {
            tx.put(&NoteWriter, hosted("second"));
            Ok(())
        })
        .await?;
    assert_eq!(first.drain(), Some(hosts(&["first"])));
    assert_eq!(second.drain(), Some(hosts(&["second"])));
    assert_eq!(all.drain(), Some(hosts(&["first", "second"])));
    assert_eq!(source.drain(), Some(notes(&["note"])));

    store
        .write(|tx| {
            tx.remove(&HostWriter, &Key::from("second"));
            Ok(())
        })
        .await?;
    assert_eq!(first.drain(), None);
    assert_eq!(second.drain(), Some(hosts(&["second"])));
    assert_eq!(all.drain(), Some(hosts(&["second"])));
    assert_eq!(source.drain(), Some(notes(&["note"])));
    assert_eq!(wakes.0.load(Ordering::Relaxed), 0);
    drop(waiting);
    Ok(())
}

enum Faulty {}

impl Route for Faulty {
    type Source = Notes;
    type Target = Hosts;

    fn affected(_: &State, _: &State, _: &Key) -> Vec<Key> {
        panic!("failed to map a note")
    }
}

#[tokio::test]
async fn a_panicking_route_only_forces_its_own_watches_to_rebuild() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut batches = store.batches();
    let mut faulty = store.watch_records([Interest::one::<Faulty>("one".into())]);
    let mut notes_watch = store.watch_records([Interest::all::<Notes>()]);
    store.write(|tx| put_notes(tx, &["a"])).await?;
    assert_eq!(faulty.drain(), Some(Changes::Rebuild));
    assert_eq!(notes_watch.drain(), Some(notes(&["a"])));
    assert_eq!(batches.try_recv()?.changed, [(Notes::NAME, "a".into())]);
    Ok(())
}
