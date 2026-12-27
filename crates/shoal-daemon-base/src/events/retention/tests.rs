use super::*;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::events::{
    EventCursor, EventKind, ShoalEventDetails, ShoalEventKind, SpaceEvent,
};
use shoal_protocol::test_support;
use shoal_store::{
    journal,
    test_support::{journal::record_deletion, seeds},
};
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
                record_deletion(tx, id, None, UnixTime::EPOCH);
                event(tx, id)?;
            }
            record_deletion(tx, "recent", None, UnixTime::now());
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
                record_deletion(tx, id, Some("repo"), UnixTime::EPOCH);
            }
            record_deletion(tx, "chat", None, UnixTime::EPOCH);
            record_deletion(tx, "unregistered", Some("gone"), UnixTime::EPOCH);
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
            record_deletion(tx, "gone", None, UnixTime::EPOCH);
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
    assert!(journal::retention::deletion(&reopened.state(), &"gone".into()).is_none());
    assert!(!started());
    Ok(())
}

/// The events of `space` after `cursor`, and whether others may be deleted.
async fn unwatched(store: &Store, space: &str, cursor: i64) -> Result<(Vec<i64>, bool)> {
    let kinds = vec![EventKind::Renamed];
    let cursor = EventCursor::new(cursor);
    let read = super::super::of_space_after(store, space.into(), kinds, cursor, u32::MAX).await?;
    let ids = read.events.iter().map(|entry| entry.id().id()).collect();
    Ok((ids, read.deleted))
}

#[tokio::test]
async fn a_watch_may_lack_events_only_where_retention_deleted_some_after_its_cursor() -> Result<()>
{
    let (_temp, store) = store().await;
    let batch = journal::BATCH as usize;
    store
        .write(move |tx| {
            seeds::bare_space(tx, &"live".into())?;
            record_deletion(tx, "gone", None, UnixTime::EPOCH);
            event(tx, "live")?;
            for _ in 0..batch + 2 {
                event(tx, "gone")?;
            }
            event(tx, "live")
        })
        .await?;
    let (gone, _) = unwatched(&store, "gone", 0).await?;
    let (live, _) = unwatched(&store, "live", 0).await?;
    assert!(!unwatched(&store, "gone", gone[0]).await?.1);

    let mut expired = plan(store.state(), &Settings::new(30), UnixTime::now()).await;
    forget_batch(&store, &expired.spaces.pop().unwrap()).await?;
    for (at, may_lack) in [(batch - 2, true), (batch - 1, false), (batch, false)] {
        let (left, deleted) = unwatched(&store, "gone", gone[at]).await?;
        assert_eq!(
            (left.len(), deleted),
            (gone.len() - batch.max(at + 1), may_lack),
            "{at}"
        );
    }
    // It kept the event at the first cursor. Nothing tells of the second,
    // where the space has none.
    assert_eq!(
        unwatched(&store, "live", live[0]).await?,
        (vec![live[1]], false)
    );
    assert_eq!(
        unwatched(&store, "live", gone[0]).await?,
        (vec![live[1]], true)
    );
    Ok(())
}

#[tokio::test]
async fn a_watch_may_lack_events_that_the_bound_dropped_after_one_it_kept() -> Result<()> {
    let (_temp, store) = store().await;
    store
        .write(|tx| {
            seeds::bare_space(tx, &"live".into())?;
            for _ in 0..3 {
                event(tx, "live")?;
            }
            Ok(())
        })
        .await?;
    let (live, _) = unwatched(&store, "live", 0).await?;
    let past = bound::PastBound {
        space: "live".into(),
        kind: bound::BoundedKind::ProgressChanged,
        dropped: vec![shoal_store::log::Sequence::new(live[1])],
    };
    store.write(move |tx| bound::drop_past(tx, &past)).await?;
    assert_eq!(
        unwatched(&store, "live", live[0]).await?,
        (vec![live[2]], true)
    );
    assert_eq!(
        unwatched(&store, "live", live[1]).await?,
        (vec![live[2]], false)
    );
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
