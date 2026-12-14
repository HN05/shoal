use super::*;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::events::{ShoalEventDetails, ShoalEventKind, SpaceEvent};
use shoal_protocol::test_support;
use shoal_store::{journal, journal::retention::deletions, test_support::seeds};
use std::path::Path;
use std::time::Duration;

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

fn removed(tx: &shoal_store::Write<'_>, id: &str, repo: Option<&str>, at: UnixTime) {
    journal::retention::record(
        tx,
        journal::retention::Deletion {
            space_id: id.into(),
            repository_id: repo.map(RepositoryId::from),
            removed_at: at,
        },
    );
}

fn event(tx: &shoal_store::Write<'_>, id: &str) -> Result<()> {
    let details = test_support::workspace_event(id, id, Path::new("/work"), SpaceEvent::Renamed);
    seeds::space_event(tx, &details)?;
    Ok(())
}

async fn expire(store: &Store, retention: &dyn Retention) -> Result<()> {
    let expiry = plan(store.state(), retention, UnixTime::now()).await;
    for space in expiry.spaces {
        while forget_batch(store, &space).await?.is_some() {}
    }
    expire_shoal(store, expiry.shoal_kept_from).await
}

#[tokio::test]
async fn expiry_keeps_live_restorable_and_file_protected_spaces() -> Result<()> {
    let (_temp, store) = store().await;
    store
        .write(|tx| {
            seeds::bare_space(tx, &"live".into())?;
            seeds::removal_record(tx, &"restorable".into(), None);
            seeds::removed_files(tx, &"filed".into(), UnixTime::MAX);
            seeds::removed_files(tx, &"expired".into(), UnixTime::EPOCH);
            for id in ["live", "restorable", "filed", "expired", "chat"] {
                removed(tx, id, None, UnixTime::EPOCH);
                event(tx, id)?;
            }
            removed(tx, "recent", None, UnixTime::now());
            event(tx, "recent")
        })
        .await?;
    expire(&store, &Settings::new(30)).await?;
    let left = store.read_log(|db| spaces(db)).await?;
    assert_eq!(left, ["live", "restorable", "filed", "recent"]);
    Ok(())
}

struct Settings {
    days: u64,
    calls: std::sync::Mutex<Vec<Option<RepositoryId>>>,
}

impl Settings {
    fn new(days: u64) -> Self {
        Self {
            days,
            calls: Default::default(),
        }
    }
}

impl Retention for Settings {
    fn of<'a>(&'a self, repository: Option<&'a RepositoryId>) -> BoxFuture<'a, Duration> {
        self.calls.lock().unwrap().push(repository.cloned());
        let days = if repository.is_some() { self.days } else { 365 };
        Box::pin(async move { Duration::from_secs(days * 86400) })
    }
}

#[tokio::test]
async fn selection_uses_only_a_snapshot_and_current_settings_once_per_repository() -> Result<()> {
    let (_temp, store) = store().await;
    store
        .write(|tx| {
            seeds::repository(tx, &test_support::repository("repo", Path::new("/repo")))?;
            for id in ["a", "b"] {
                removed(tx, id, Some("repo"), UnixTime::EPOCH);
            }
            removed(tx, "chat", None, UnixTime::EPOCH);
            removed(tx, "unregistered", Some("gone"), UnixTime::EPOCH);
            Ok(())
        })
        .await?;
    let state = store.state();
    store.shutdown().await;
    let now = UnixTime::from_seconds(30 * 86400);
    for (days, count) in [(31, 0), (30, 2)] {
        let settings = Settings::new(days);
        let expiry = plan(state.clone(), &settings, now).await;
        assert_eq!(expiry.spaces.len(), count);
        assert_eq!(
            settings.calls.into_inner().unwrap(),
            [Some("repo".into()), None]
        );
    }
    Ok(())
}

#[tokio::test]
async fn expiry_resumes_after_a_snapshot_and_restart() -> Result<()> {
    let (temp, store) = store().await;
    store
        .write(|tx| {
            removed(tx, "gone", None, UnixTime::EPOCH);
            super::super::started::mark(tx, &"gone".into());
            for _ in 0..=journal::BATCH {
                event(tx, "gone")?;
            }
            Ok(())
        })
        .await?;
    let expired = plan(store.state(), &Settings::new(30), UnixTime::now())
        .await
        .spaces
        .pop()
        .unwrap();
    assert_eq!(forget_batch(&store, &expired).await?, Some("gone".into()));
    store.take_snapshot().await?;
    store.shutdown().await;
    let reopened = shoal_store::test_support::unsynced_store_with(
        temp.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await?;
    let started = || super::super::started::agent_started(&reopened.state(), &"gone".into());
    assert!(started());
    assert_eq!(reopened.read_log(|db| spaces(db)).await?, ["gone"]);
    expire(&reopened, &Settings::new(30)).await?;
    assert_eq!(
        reopened.read_log(|db| spaces(db)).await?,
        Vec::<String>::new()
    );
    assert_eq!(deletions(&reopened.state()).count(), 0);
    assert!(!started());
    Ok(())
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
    expire(&store, &Settings::new(30)).await.unwrap();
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
