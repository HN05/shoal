use std::path::Path;

use super::*;
use shoal_protocol::events::{AgentStateEvent, EventCursor, SpaceEvent};
use shoal_protocol::log::LogEntry;
use shoal_protocol::state::AgentState;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

/// A store in a temporary state directory.
async fn store() -> (tempfile::TempDir, Store) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    (
        temp,
        shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
            .await
            .unwrap(),
    )
}

/// Journal `event` for the workspace `id` and return its journal ID.
fn record(db: &rusqlite::Connection, id: &str, event: SpaceEvent) -> anyhow::Result<EventCursor> {
    let details = test_support::workspace_event(id, id, Path::new("/fix"), event);
    Ok(EventCursor::new(seeds::space_event(db, &details)?))
}

fn created() -> SpaceEvent {
    SpaceEvent::Created {
        base_ref: None,
        base_workspace: None,
        parent: None,
    }
}

fn working() -> SpaceEvent {
    SpaceEvent::AgentState {
        agent_state: AgentStateEvent {
            state: Some(AgentState::Working),
        },
    }
}

fn kinds(entries: &[LogEntry]) -> Vec<EventKind> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            LogEntry::Event(event) => Some(event.details.kind()),
            _ => None,
        })
        .collect()
}

fn ids(entries: &[LogEntry]) -> Vec<EventCursor> {
    entries.iter().map(LogEntry::id).collect()
}

#[tokio::test]
async fn a_restore_shows_as_restored_rather_than_created_again() {
    let (_temp, store) = store().await;
    store
        .write(|db| {
            for event in [
                created(),
                SpaceEvent::Removed { parent: None },
                created(),
                SpaceEvent::Ready,
                SpaceEvent::Restored,
            ] {
                record(db, "fix", event)?;
            }
            anyhow::Ok(())
        })
        .await
        .unwrap();
    let entries = read(&store, "fix".into(), LogFilter::Entries, 50)
        .await
        .unwrap()
        .entries;
    assert_eq!(
        kinds(&entries),
        [EventKind::Created, EventKind::Removed, EventKind::Restored]
    );
    let all = read(&store, "fix".into(), LogFilter::All, 50)
        .await
        .unwrap()
        .entries;
    assert_eq!(all.len(), 5);
}

/// The journal IDs of the entries and of every event that `fix` records,
/// between another space's events, in a history longer than a batch.
async fn long_history(store: &Store) -> (Vec<EventCursor>, Vec<EventCursor>) {
    store
        .write(|db| {
            let (mut entries, mut every) = (Vec::new(), Vec::new());
            let created = record(db, "fix", created())?;
            entries.push(created);
            every.push(created);
            for turn in 0..1200 {
                record(db, "other", SpaceEvent::Restored)?;
                // Ready is no entry, so a batch holds rows that do not show.
                every.push(record(db, "fix", SpaceEvent::Ready)?);
                let entry = record(db, "fix", SpaceEvent::Restored)?;
                entries.push(entry);
                every.push(entry);
                if turn % 3 == 0 {
                    every.push(record(db, "fix", working())?);
                }
            }
            anyhow::Ok((entries, every))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_space_s_log_reads_its_newest_entries_across_batches() {
    let (_temp, store) = store().await;
    let (entries, _) = long_history(&store).await;
    let newest = read(&store, "fix".into(), LogFilter::Entries, 1000)
        .await
        .unwrap()
        .entries;
    assert_eq!(ids(&newest), entries[entries.len() - 1000..]);
    let whole = read(&store, "fix".into(), LogFilter::Entries, 5000)
        .await
        .unwrap()
        .entries;
    assert_eq!(ids(&whole), entries);
}

#[tokio::test]
async fn every_event_of_a_space_s_log_includes_its_agent_states_in_order() {
    let (_temp, store) = store().await;
    let (_, every) = long_history(&store).await;
    let newest = read(&store, "fix".into(), LogFilter::All, 600)
        .await
        .unwrap()
        .entries;
    assert_eq!(ids(&newest), every[every.len() - 600..]);
    let found = kinds(&newest);
    assert!(found.contains(&EventKind::AgentState), "{found:?}");
}
