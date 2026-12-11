use std::sync::Arc;

use shoal_forge_types::updates::UpdateKind;

use super::*;
use crate::stand_in::{StandIn, record, service};

#[test]
fn a_rate_limited_poll_waits_for_the_limit_but_at_least_the_interval() {
    let limit = |until| {
        anyhow::Error::new(shoal_forge::transport::limits::RateLimited {
            host: "forge.example".into(),
            limit: None,
            until,
        })
        .context("GET issues/8")
    };
    let (updates, interval) = limited_poll(
        Err(limit(UnixTime::from_seconds(1_600))),
        UnixTime::from_seconds(1_000),
    )
    .unwrap();
    assert!(updates.is_empty());
    assert_eq!(interval, Duration::from_secs(600));
    let (_, interval) = limited_poll(
        Err(limit(UnixTime::from_seconds(1_001))),
        UnixTime::from_seconds(1_000),
    )
    .unwrap();
    assert_eq!(interval, POLL_INTERVAL);
    let error = limited_poll(
        Err(anyhow::anyhow!("HTTP 500")),
        UnixTime::from_seconds(1_000),
    )
    .unwrap_err();
    assert_eq!(format!("{error:#}"), "HTTP 500");
}

#[tokio::test(start_paused = true)]
async fn a_rate_limited_watch_keeps_polling_after_the_limit() {
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let result = wait_for_updates(None, &mut tokio::sync::watch::channel(0).1, || async {
        match attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            0 => Err(anyhow::Error::new(
                shoal_forge::transport::limits::RateLimited {
                    host: "forge.example".into(),
                    limit: None,
                    until: UnixTime::EPOCH,
                },
            )),
            _ => Err(anyhow::anyhow!("HTTP 500")),
        }
    })
    .await;
    assert_eq!(format!("{:#}", result.unwrap_err()), "HTTP 500");
    assert_eq!(attempts.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn polling_wakes_for_a_single_result_and_timeout_has_no_update() {
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let started = tokio::time::Instant::now();
    let result = wait_for_updates(
        watch_deadline(Some(3600)),
        &mut tokio::sync::watch::channel(0).1,
        || async {
            Ok(
                if attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                    Vec::new()
                } else {
                    vec![Update {
                        url: "pr".into(),
                        kind: UpdateKind::CiCompleted,
                        message: "review passed".into(),
                        delivery: String::new(),
                        check: None,
                        workspace: None,
                    }]
                },
            )
        },
    )
    .await
    .unwrap();
    assert!(!result.timed_out);
    assert_eq!(result.updates.len(), 1);
    assert_eq!(tokio::time::Instant::now() - started, POLL_INTERVAL);
    let started = tokio::time::Instant::now();
    let result = wait_for_updates(
        watch_deadline(Some(75)),
        &mut tokio::sync::watch::channel(0).1,
        || async { Ok(Vec::new()) },
    )
    .await
    .unwrap();
    assert!(result.timed_out && result.updates.is_empty());
    assert_eq!(
        tokio::time::Instant::now() - started,
        Duration::from_secs(75)
    );
    let error = wait_for_updates(
        watch_deadline(Some(3600)),
        &mut tokio::sync::watch::channel(0).1,
        || async { anyhow::bail!("lookup failed") },
    )
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "lookup failed");
}

#[tokio::test(start_paused = true)]
async fn queued_background_updates_wake_a_wait_before_its_next_poll() {
    let (queue, mut queued) = tokio::sync::watch::channel(0);
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let started = tokio::time::Instant::now();
    let wait = wait_for_updates(None, &mut queued, || async {
        Ok(
            if attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                queue.send_modify(|count| *count += 1);
                Vec::new()
            } else {
                vec![Update {
                    url: "pr".into(),
                    kind: UpdateKind::Comment,
                    message: "queued".into(),
                    delivery: String::new(),
                    check: None,
                    workspace: None,
                }]
            },
        )
    });
    assert_eq!(wait.await.unwrap().updates[0].message, "queued");
    assert_eq!(tokio::time::Instant::now(), started);
}

#[tokio::test(start_paused = true)]
async fn polling_without_a_timeout_stays_unbounded() {
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let started = tokio::time::Instant::now();
    let result = wait_for_updates(None, &mut tokio::sync::watch::channel(0).1, || async {
        if attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 120 {
            Ok(vec![Update {
                url: "pr".into(),
                kind: UpdateKind::CiCompleted,
                message: "review passed".into(),
                delivery: String::new(),
                check: None,
                workspace: None,
            }])
        } else {
            Ok(Vec::new())
        }
    })
    .await
    .unwrap();
    assert!(!result.timed_out);
    assert_eq!(result.updates.len(), 1);
    assert_eq!(
        tokio::time::Instant::now() - started,
        Duration::from_secs(3600)
    );
}

/// The links' service over a recorded workspace, with the stand-in daemon
/// that knows it.
async fn unclaimed_fixture() -> (tempfile::TempDir, Arc<crate::Links>, StandIn, SpaceId) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED);
    let store = store.await.unwrap();
    let workspace =
        shoal_protocol::test_support::workspace("workspace", "repo", "fix", root.path());
    record(&store, &workspace).await;
    let links = service(root.path(), store, "");
    let daemon = StandIn {
        workspaces: vec![workspace.clone()],
        ..StandIn::default()
    };
    (root, links, daemon, workspace.id)
}

/// A hang guard, not a deadline: the awaited read takes no claim.
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), future)
        .await
        .expect("a poll waited for the item claim")
}

#[tokio::test]
async fn a_poll_that_finds_nothing_pending_takes_no_item_claim() {
    let (_root, links, _daemon, id) = unclaimed_fixture().await;
    let _held = links.claims.space_items([&id]).await.unwrap();
    let keys = ["fix".to_owned()];
    let pending = Pending {
        id: &id,
        keys: &keys,
        children: &[],
        kind: None,
    };

    let updates = bounded(links.claimed_pending(pending)).await.unwrap();

    assert!(updates.is_empty(), "{updates:?}");
}

#[tokio::test]
async fn a_poll_that_observed_nothing_takes_no_item_claim() {
    let (_root, links, daemon, id) = unclaimed_fixture().await;
    let _held = links.claims.space_items([&id]).await.unwrap();
    let all = Selection::default();
    let start = links.poll_start_at(UnixTime::from_seconds(1));
    let recorded = (links).record_observed(
        &daemon,
        &id,
        Vec::new(),
        &all,
        BranchReport::Conflicts,
        start,
    );

    let updates = bounded(recorded).await.unwrap();

    assert!(updates.is_empty(), "{updates:?}");
}

#[tokio::test(start_paused = true)]
async fn blocked_gate_and_remote_poll_respect_the_timeout() {
    let gate = tokio::sync::Mutex::new(());
    let held = gate.lock().await;
    let (_queued, mut changes) = tokio::sync::watch::channel(0);
    let started = tokio::time::Instant::now();
    let blocked = wait_for_updates(watch_deadline(Some(1)), &mut changes, || async {
        let _guard = gate.lock().await;
        Ok(Vec::new())
    });
    let result = blocked.await.unwrap();
    assert!(result.timed_out);
    assert!(result.updates.is_empty());
    assert_eq!(
        tokio::time::Instant::now() - started,
        Duration::from_secs(1)
    );
    drop(held);
    let started = tokio::time::Instant::now();
    let pending = wait_for_updates(watch_deadline(Some(1)), &mut changes, std::future::pending);
    let result = pending.await.unwrap();
    assert!(result.timed_out);
    assert!(result.updates.is_empty());
    assert_eq!(
        tokio::time::Instant::now() - started,
        Duration::from_secs(1)
    );
}
