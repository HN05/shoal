use anyhow::Result;
use tempfile::TempDir;

use super::*;
use crate::claims::{ClaimId, ClaimKind, ClaimMode, ClaimsKind, StoredClaim};
use crate::test_kinds::{Host, HostWriter, Hosts, Note, NoteWriter, Notes, SCHEMAS};
use crate::test_support::{seeds, watches::wait};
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
        .filter_map(|(i, waiting)| (waiting.wakes() > 0).then_some(i))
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
    let waiting = wait(&mut watch);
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
    assert_eq!(waiting.wakes(), 0);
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

#[tokio::test]
async fn readiness_leaves_the_changes_for_the_next_drain() -> Result<()> {
    let (_dir, store) = store().await?;
    let mut watch = store.watch_records([Interest::all::<Notes>()]);
    store.write(|tx| put_notes(tx, &["a"])).await?;
    watch.ready().await;
    assert_eq!(watch.drain(), Some(notes(&["a"])));
    let mut ready = std::pin::pin!(watch.ready());
    crate::test_support::watches::poll_pending(ready.as_mut());
    Ok(())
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
    let waiting = wait(&mut other);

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
    assert_eq!(waiting.wakes(), 0);
    drop(waiting);
    Ok(())
}

enum DeclaredHosts {}

impl Declared for DeclaredHosts {
    type Target = Hosts;

    fn affected(_: &State, _: &State, affected: Vec<Affected>) -> Vec<Key> {
        (affected.into_iter())
            .filter_map(|affected| match affected {
                Affected::Space(id) => Some(Key::new(id.as_str())),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn a_declared_route_maps_what_each_kind_declares_it_affects() -> Result<()> {
    let (_dir, store) = store().await?;
    store
        .write(|tx| {
            for id in ["first", "second"] {
                tx.put(&HostWriter, Host { id: id.into() });
            }
            tx.put(&NoteWriter, hosted("first"));
            Ok(())
        })
        .await?;
    let mut declared = store.watch_records([Interest::declared::<DeclaredHosts>()]);

    store
        .write(|tx| {
            tx.put(&NoteWriter, hosted("second"));
            Ok(())
        })
        .await?;
    assert_eq!(declared.drain(), Some(hosts(&["first", "second"])));

    let waiting = wait(&mut declared);
    store
        .write(|tx| {
            tx.put(&HostWriter, Host { id: "third".into() });
            put_notes(tx, &["unhosted"])
        })
        .await?;
    assert_eq!(waiting.wakes(), 0);
    drop(waiting);
    drop(declared);
    assert_eq!(store.record_watchers(), 0);
    Ok(())
}

/// Maps what hosts declare, but not notes.
enum HostsAlone {}

impl Declared for HostsAlone {
    type Target = Hosts;

    fn follows(kind: &str) -> bool {
        kind != Notes::NAME
    }

    fn affected(before: &State, after: &State, affected: Vec<Affected>) -> Vec<Key> {
        DeclaredHosts::affected(before, after, affected)
    }
}

#[tokio::test]
async fn a_declared_route_skips_the_kinds_it_does_not_follow() -> Result<()> {
    let (_dir, store) = store().await?;
    store
        .write(|tx| {
            tx.put(&HostWriter, Host { id: "first".into() });
            Ok(())
        })
        .await?;
    let mut every = store.watch_records([Interest::declared::<DeclaredHosts>()]);
    let mut alone = store.watch_records([Interest::declared::<HostsAlone>()]);
    store
        .write(|tx| {
            tx.put(&NoteWriter, hosted("first"));
            Ok(())
        })
        .await?;
    assert_eq!(every.drain(), Some(hosts(&["first"])));
    assert_eq!(alone.drain(), None);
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

/// The notes whose text names a space.
struct NotesOfSpace;

impl SpaceDependents for NotesOfSpace {
    type Target = Notes;

    fn dependents(state: &State, space: &SpaceId) -> Vec<Key> {
        (state.find::<Notes>(&crate::test_kinds::BY_TEXT, &Key::new(space.as_str())))
            .map(|note| Key::new(note.id.as_str()))
            .collect()
    }
}

#[tokio::test]
async fn a_space_s_change_reaches_what_depends_on_it_on_both_sides() -> Result<()> {
    let (_dir, store) = store().await?;
    store
        .write(|tx| {
            for (id, space) in [("a", "first"), ("b", "second")] {
                let note = Note {
                    text: space.to_owned(),
                    ..Note::new(id)
                };
                tx.put(&NoteWriter, note);
            }
            Ok(())
        })
        .await?;
    let mut watch = store.watch_records([Interest::space_dependents::<
        crate::space_records::SpaceKind,
        NotesOfSpace,
    >()]);

    store
        .write(|tx| seeds::bare_space(tx, &"first".into()))
        .await?;
    assert_eq!(watch.drain(), Some(notes(&["a"])));
    store
        .write(|tx| seeds::forget_space(tx, &"first".into()))
        .await?;
    assert_eq!(watch.drain(), Some(notes(&["a"])));
    store
        .write(|tx| seeds::bare_space(tx, &"third".into()))
        .await?;
    assert_eq!(watch.drain(), None);
    Ok(())
}

#[test]
fn combined_changes_keep_every_key_until_one_side_rebuilds() {
    assert_eq!(notes(&["a"]).and(notes(&["b"])), notes(&["a", "b"]));
    assert_eq!(notes(&["a"]).and(Changes::Rebuild), Changes::Rebuild);
}
