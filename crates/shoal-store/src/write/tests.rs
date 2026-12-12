use anyhow::Result;
use tempfile::TempDir;

use super::*;
use crate::log::{EntryClass, Query, Sequence};
use crate::test_kinds::{
    Child, ChildWriter, Children, Guard, GuardWriter, Host, HostWriter, Note, NoteWriter, Notes,
    Pin, PinWriter, Pins, SCHEMAS, Step,
};
use crate::{Store, test_support::unsynced_store_with};

async fn store() -> Result<(TempDir, Store)> {
    let dir = tempfile::tempdir()?;
    let store = unsynced_store_with(dir.path().join("state.db"), SCHEMAS).await?;
    Ok((dir, store))
}

/// Run `change` in a write of `store`, as its error when it fails.
async fn write(store: &Store, change: impl FnOnce(&Write<'_>) + Send + 'static) -> Result<()> {
    store
        .write(move |tx| {
            change(tx);
            Ok(())
        })
        .await
}

fn tagged(id: &str, tag: &str) -> Note {
    Note {
        tag: Some(tag.to_owned()),
        ..Note::new(id)
    }
}

fn child(id: &str, note: &str) -> Child {
    Child {
        id: id.to_owned(),
        note: note.to_owned(),
    }
}

fn notes(store: &Store) -> Vec<String> {
    let state = store.state();
    state.all::<Notes>().map(|note| note.id.clone()).collect()
}

/// The kind, key and whether it puts, of each state entry the log keeps.
async fn state_entries(store: &Store) -> Result<Vec<(String, String, bool)>> {
    let query = Query {
        class: Some(EntryClass::State),
        ..Query::after(Sequence::START, 1000)
    };
    let entries = store
        .read_log(move |db| crate::log::entries(db, &query))
        .await?;
    Ok((entries.into_iter())
        .map(|entry| {
            let header = entry.header;
            (
                header.kind.unwrap(),
                header.key.unwrap(),
                entry.body.is_some(),
            )
        })
        .collect())
}

#[tokio::test]
async fn a_commit_publishes_its_records_before_its_caller_hears_and_a_rollback_nothing()
-> Result<()> {
    let (_dir, store) = store().await?;
    write(&store, |tx| tx.put(&NoteWriter, Note::new("a"))).await?;
    assert_eq!(notes(&store), ["a"]);
    let failed = store
        .write(|tx| -> Result<()> {
            tx.put(&NoteWriter, Note::new("b"));
            anyhow::bail!("the operation failed")
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(notes(&store), ["a"]);
    let state = store.state();
    assert_eq!(state.sequence(), store.watch_log().borrow().to_owned());
    Ok(())
}

#[tokio::test]
async fn a_write_reads_its_own_changes_and_a_write_that_changes_nothing_appends_nothing()
-> Result<()> {
    let (_dir, store) = store().await?;
    let seen = store
        .write(|tx| {
            tx.put(&NoteWriter, Note::new("a"));
            Ok(tx.state().get::<Notes>(&Key::from("a")).is_some())
        })
        .await?;
    assert!(seen);
    write(&store, |tx| tx.put(&NoteWriter, Note::new("a"))).await?;
    write(&store, |tx| {
        tx.put(&NoteWriter, Note::new("gone"));
        tx.remove(&NoteWriter, &Key::from("gone"));
    })
    .await?;
    let entries = state_entries(&store).await?;
    assert_eq!(entries, [("notes".into(), "a".into(), true)]);
    Ok(())
}

#[tokio::test]
async fn a_reference_to_a_missing_record_is_refused() -> Result<()> {
    let (_dir, store) = store().await?;
    let orphan = write(&store, |tx| tx.put(&ChildWriter, child("c", "missing"))).await;
    let error = format!("{:#}", orphan.unwrap_err());
    assert!(error.contains("notes missing"), "{error}");
    Ok(())
}

#[tokio::test]
async fn a_unique_index_refuses_a_second_holder_but_lets_a_write_move_its_key() -> Result<()> {
    let (_dir, store) = store().await?;
    write(&store, |tx| tx.put(&NoteWriter, tagged("a", "t"))).await?;
    let taken = write(&store, |tx| tx.put(&NoteWriter, tagged("b", "t"))).await;
    let error = format!("{:#}", taken.unwrap_err());
    assert!(error.contains("by_tag t"), "{error}");
    write(&store, |tx| {
        tx.put(&NoteWriter, tagged("a", "u"));
        tx.put(&NoteWriter, tagged("b", "t"));
    })
    .await?;
    assert_eq!(notes(&store), ["a", "b"]);
    Ok(())
}

#[tokio::test]
async fn a_lifecycle_moves_only_as_its_kind_declares() -> Result<()> {
    let (_dir, store) = store().await?;
    let closed = Note {
        state: Step::Closed,
        ..Note::new("a")
    };
    write(&store, |tx| tx.put(&NoteWriter, Note::new("a"))).await?;
    write(&store, move |tx| tx.put(&NoteWriter, closed)).await?;
    let reopened = write(&store, |tx| tx.put(&NoteWriter, Note::new("a"))).await;
    let error = format!("{:#}", reopened.unwrap_err());
    assert!(error.contains("never moves from closed to open"), "{error}");
    Ok(())
}

#[tokio::test]
async fn a_put_journals_the_event_its_kind_derives_from_the_record_the_write_began_with()
-> Result<()> {
    let (_dir, store) = store().await?;
    let space = shoal_ids::space_ids::SpaceId::from("space");
    let seeded = space.clone();
    (store.write(move |tx| crate::test_support::seeds::bare_space(tx, &seeded))).await?;
    let note = |state, text: &str| Note {
        state,
        text: text.to_owned(),
        ..Note::new("a")
    };
    write(&store, move |tx| {
        tx.put(&NoteWriter, note(Step::Open, "space"))
    })
    .await?;
    write(&store, move |tx| {
        tx.put(&NoteWriter, note(Step::Closed, "space"));
        tx.put(&NoteWriter, note(Step::Closed, "space"));
    })
    .await?;
    write(&store, move |tx| {
        tx.put(&NoteWriter, note(Step::Closed, "space"))
    })
    .await?;
    let kinds = (store.read_log(move |db| crate::test_support::journal::kinds(db, &space))).await?;
    // The seed journals the space's creation; the note's close journals one
    // completion.
    assert_eq!(kinds, ["created", "completed"]);
    Ok(())
}

#[tokio::test]
async fn a_removal_cascades_to_its_referrers_as_entries_of_their_own() -> Result<()> {
    let (_dir, store) = store().await?;
    write(&store, |tx| {
        tx.put(&NoteWriter, Note::new("a"));
        tx.put(&ChildWriter, child("c", "a"));
    })
    .await?;
    write(&store, |tx| {
        tx.remove(&NoteWriter, &Key::from("a"));
    })
    .await?;
    let state = store.state();
    assert_eq!(state.all::<Children>().count(), 0);
    let entries = state_entries(&store).await?;
    let removals: Vec<_> = (entries.iter())
        .filter(|(.., put)| !put)
        .map(|(kind, key, _)| format!("{kind} {key}"))
        .collect();
    assert_eq!(removals, ["children c", "notes a"]);
    Ok(())
}

#[tokio::test]
async fn a_refusing_referrer_keeps_its_record_until_it_goes_first() -> Result<()> {
    let (_dir, store) = store().await?;
    let guard = Guard {
        id: "g".into(),
        note: "a".into(),
    };
    write(&store, move |tx| {
        tx.put(&NoteWriter, Note::new("a"));
        tx.put(&GuardWriter, guard);
    })
    .await?;
    let refused = write(&store, |tx| {
        tx.remove(&NoteWriter, &Key::from("a"));
    })
    .await;
    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("guards g"), "{error}");
    write(&store, |tx| {
        tx.remove(&GuardWriter, &Key::from("g"));
        tx.remove(&NoteWriter, &Key::from("a"));
    })
    .await?;
    assert!(notes(&store).is_empty());
    Ok(())
}

#[tokio::test]
async fn an_index_finds_the_records_it_maps_a_key_to() -> Result<()> {
    let (_dir, store) = store().await?;
    write(&store, |tx| {
        for (id, text) in [("a", "x"), ("b", "y"), ("c", "x")] {
            let note = Note {
                text: text.into(),
                ..Note::new(id)
            };
            tx.put(&NoteWriter, note);
        }
    })
    .await?;
    let state = store.state();
    let found: Vec<_> = (state.find::<Notes>(&crate::test_kinds::BY_TEXT, &Key::from("x")))
        .map(|note| note.id.as_str())
        .collect();
    assert_eq!(found, ["a", "c"]);
    Ok(())
}

#[tokio::test]
async fn a_test_connection_refuses_a_kind_core_lacks() -> Result<()> {
    let mut db = crate::test_support::migrated_with(SCHEMAS)?;
    let tx = Write::begin(&mut db)?;
    tx.put(&NoteWriter, Note::new("a"));
    let error = format!("{:#}", tx.commit().unwrap_err());
    assert!(error.contains("no records of kind notes"), "{error}");
    Ok(())
}

#[tokio::test]
async fn a_removal_clears_the_references_that_clear_and_keeps_their_records() -> Result<()> {
    let (_dir, store) = store().await?;
    let pin = Pin {
        id: "p".into(),
        note: Some("a".into()),
        host: Some("h".into()),
    };
    write(&store, move |tx| {
        tx.put(&HostWriter, Host { id: "h".into() });
        tx.put(&NoteWriter, Note::new("a"));
        tx.put(&PinWriter, pin);
    })
    .await?;
    write(&store, |tx| {
        tx.remove(&NoteWriter, &Key::from("a"));
    })
    .await?;
    let pinned = |store: &Store| store.state().get::<Pins>(&Key::from("p")).cloned();
    let cleared = Pin {
        id: "p".into(),
        note: None,
        host: Some("h".into()),
    };
    assert_eq!(pinned(&store), Some(cleared.clone()));
    write(&store, |tx| {
        tx.remove(&HostWriter, &Key::from("h"));
    })
    .await?;
    let unhosted = Pin {
        host: None,
        ..cleared
    };
    assert_eq!(pinned(&store), Some(unhosted));
    Ok(())
}
