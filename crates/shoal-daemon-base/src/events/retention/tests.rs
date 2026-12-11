use super::*;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_protocol::events::{EventDetails, ShoalEventDetails, ShoalEventKind, SpaceEvent};
use shoal_protocol::test_support;
use shoal_store::{journal, test_support::seeds};
use std::path::Path;
use std::time::Duration;

/// A removed space's events stay a month, and Shoal's own a year.
struct Fixed;

impl Retention for Fixed {
    fn of<'a>(&'a self, repository: Option<&'a RepositoryId>) -> BoxFuture<'a, Duration> {
        let days = if repository.is_some() { 30 } else { 365 };
        Box::pin(async move { Duration::from_secs(days * 24 * 3600) })
    }
}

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

/// The spaces with events, in the order of their first one.
fn spaces(db: &Connection) -> Result<Vec<String>> {
    let mut spaces = Vec::new();
    for entry in shoal_store::test_support::journal::entries(db)? {
        let space = entry.space.map(|space| space.as_str().to_owned());
        if let Some(space) = space.filter(|space| !spaces.contains(space)) {
            spaces.push(space);
        }
    }
    Ok(spaces)
}

/// Journal `details`, `age` seconds ago.
fn journal_at(db: &Connection, details: &EventDetails, age: i64) -> Result<()> {
    let at = UnixTime::now() - Duration::from_secs(age.unsigned_abs());
    seeds::space_event_at(db, details, at)?;
    Ok(())
}

/// Journal `event` for the workspace `id`, `age` seconds ago.
fn journal(db: &Connection, id: &str, event: SpaceEvent, age: i64) -> Result<()> {
    let details = test_support::workspace_event(id, id, Path::new("/work"), event);
    journal_at(db, &details, age)
}

fn created() -> SpaceEvent {
    SpaceEvent::Created {
        base_ref: None,
        base_workspace: None,
        parent: None,
    }
}

#[tokio::test]
async fn gone_spaces_keep_their_events_for_the_retention_after_their_removal() {
    let (_temp, store) = store().await;
    let decade = 3651 * 24 * 3600;
    store
        .write(move |db| {
            journal(db, "long-gone", created(), decade + 60)?;
            journal(
                db,
                "long-gone",
                SpaceEvent::Removed { parent: None },
                decade,
            )?;
            // A later event of a gone space, such as one its kept files
            // record as they expire, does not extend its retention.
            journal(db, "long-gone", SpaceEvent::Renamed, 0)?;
            journal(db, "just-removed", SpaceEvent::Removed { parent: None }, 0)?;
            journal(
                db,
                "restorable",
                SpaceEvent::Removed { parent: None },
                decade,
            )?;
            let repository = test_support::repository("repo", Path::new("/repo"));
            seeds::repository(db, &repository)?;
            seeds::removal_record(db, &"restorable".into(), Some("repo"));
            let chat = EventDetails {
                worktree: None,
                ..test_support::workspace_event(
                    "chat",
                    "chat",
                    Path::new("/"),
                    SpaceEvent::Removed { parent: None },
                )
            };
            journal_at(db, &chat, decade)
        })
        .await
        .unwrap();
    expire(&store, &Fixed).await.unwrap();
    let left = store.write(|db| spaces(db)).await.unwrap();
    assert_eq!(left, ["just-removed", "restorable"]);
}

#[tokio::test]
async fn shoal_s_own_events_stay_for_the_global_retention() {
    let (_temp, store) = store().await;
    let decade = 3651 * 24 * 3600;
    let shoal = |db: &shoal_store::Write<'_>, version: &str, age: u64| {
        let mut started = ShoalEventDetails::new(ShoalEventKind::DaemonStarted);
        started.version = Some(version.into());
        journal::append_shoal(db, &started)?;
        let at = UnixTime::now() - Duration::from_secs(age);
        shoal_store::test_support::journal::retime_newest(db, at)?;
        anyhow::Ok(())
    };
    store
        .write(move |db| {
            shoal(db, "old", decade)?;
            shoal(db, "new", 0)?;
            Ok(())
        })
        .await
        .unwrap();
    expire(&store, &Fixed).await.unwrap();
    let left = store
        .read(|db| shoal_store::test_support::journal::entries(db))
        .await
        .unwrap();
    let left: Vec<_> = (left.into_iter())
        .filter_map(|entry| match entry.record {
            shoal_store::journal::JournalRecord::Shoal(details) => Some(details.version),
            _ => None,
        })
        .collect();
    assert_eq!(left, [Some("new".to_owned())]);
}
