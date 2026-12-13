use super::*;
use crate::time::UnixTime;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Store;
use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::seeds;

/// A queue entry of repository `repo` a test records, with the time its
/// start was last seen.
struct Row {
    entry: crate::queue::store::seeds::QueueEntry,
    record: serde_json::Value,
}

impl Row {
    /// A launch the daemon starts.
    fn launch(id: &str, state: EntryState, space: Option<&str>, seen: Option<i64>) -> Self {
        let entry = crate::queue::store::seeds::QueueEntry {
            repository: Some("repo".into()),
            space: space.map(Into::into),
            ..crate::queue::store::seeds::QueueEntry::new(id, QueueKind::Launch, state)
        };
        let record = serde_json::json!({
            "kind": "launch", "entry": stored_entry(id, seen), "plan": {"launch": {}}, "env": {},
        });
        Self { entry, record }
    }

    /// A starting restore of `execution` in `workspace`, which the daemon
    /// starts with an environment, or else a waiting wrapper carries out.
    fn restore(id: &str, execution: &str, started_here: bool) -> Self {
        let entry = crate::queue::store::seeds::QueueEntry {
            repository: Some("repo".into()),
            space: Some("workspace".into()),
            execution: Some(execution.into()),
            ..crate::queue::store::seeds::QueueEntry::new(
                id,
                QueueKind::Restore,
                EntryState::Starting,
            )
        };
        let mut record =
            serde_json::json!({"kind": "restore", "entry": stored_entry(id, Some(99))});
        if started_here {
            record["env"] = serde_json::json!({});
        }
        Self { entry, record }
    }
}

/// What every entry keeps, named `id`, of codex, last seen at `seen`.
fn stored_entry(id: &str, seen: Option<i64>) -> serde_json::Value {
    let mut entry = serde_json::json!({"name": id, "agent": "codex", "created_at": 0});
    if let Some(seen) = seen {
        entry["seen_at"] = seen.into();
    }
    entry
}

fn row(db: &shoal_store::Write<'_>, row: Row) -> Result<()> {
    crate::queue::store::seeds::queue_entry_with(db, &row.entry, row.record)
}

async fn database() -> Result<(tempfile::TempDir, Store)> {
    let root = tempfile::tempdir()?;
    let store = Store::open(root.path().join("state.sqlite"), crate::migrations::TESTED).await?;
    store
        .write(|db| {
            seeds::ready_workspace(db, "repo", "workspace", "work")?;
            let launch = |id, space| Row::launch(id, EntryState::Starting, space, Some(99));
            row(db, launch("launch", None))?;
            row(db, launch("opened", Some("workspace")))?;
            row(db, Row::restore("restore", "execution", true))?;
            Ok(())
        })
        .await?;
    Ok((root, store))
}

fn remaining(state: &shoal_store::State) -> Vec<String> {
    let mut ids: Vec<String> = (shoal_store::agent_queue::all(state).into_iter())
        .map(|entry| entry.id.to_string())
        .collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn expiry_commits_deletions_and_returns_only_reportable_failures() -> Result<()> {
    let (_root, store) = database().await?;
    store
        .write(|tx| {
            let starting = |id, seen| Row::launch(id, EntryState::Starting, None, seen);
            row(tx, starting("held", Some(99)))?;
            row(tx, starting("boundary", Some(100)))?;
            row(tx, starting("recent", Some(101)))?;
            row(tx, starting("unseen", None))?;
            row(
                tx,
                Row::launch("queued", EntryState::Queued, None, Some(99)),
            )?;
            row(tx, Row::restore("wrapper", "wrapper", false))?;
            let held = HashSet::from(["held".into()]);
            let (failures, follow_ups) = expire_starts(tx, &held, UnixTime::from_seconds(100))?;
            assert_eq!(failures.len(), 3);
            // An ended launch frees its place in the queue.
            assert_eq!(follow_ups, FollowUps::wake_queue());
            assert!(
                failures.contains(&FollowUps::notify(Some(&"launch".into()), shoal_protocol::alerts::AlertKind::QueueFailed, "launch did not start from the agent queue: its launch ended without opening the workspace".into())),
                "{failures:?}"
            );
            // A launch in a recorded space stays there as failed.
            assert!(
                failures.contains(&FollowUps::call(crate::follow_ups::Call::LaunchFailed("workspace".into(), ENDED.into()))),
                "{failures:?}"
            );
            let state = tx.state();
            let kept: Vec<String> = (crate::queue::failures::stored::all(&state))
                .map(|failed| failed.id.to_string())
                .collect();
            assert_eq!(kept, ["opened"]);
            assert!(
                failures.contains(&FollowUps::notify_space(&"restore".into(), &"workspace".into(), shoal_protocol::alerts::AlertKind::QueueFailed, "restore did not start from the agent queue: its restore ended before the agent started".into())),
                "{failures:?}"
            );
            assert_eq!(
                remaining(&tx.state()),
                ["boundary", "held", "queued", "recent", "unseen", "wrapper"]
            );
            let again = expire_starts(tx, &held, UnixTime::from_seconds(100))?;
            assert_eq!(again, (Vec::new(), FollowUps::default()));
            Ok(())
        })
        .await
}

#[tokio::test]
async fn explicit_failure_settles_only_known_spaces_and_reports_once() -> Result<()> {
    use crate::follow_ups::Call;
    use crate::queue::failures::{FailureEffects, fail_start};
    let (_root, store) = database().await?;
    store
        .write(|tx| {
            let opened = "opened".into();
            let space = SpaceId::from("workspace");
            assert_eq!(
                fail_start(tx, &opened, "error")?,
                FailureEffects {
                    before_renewal: FollowUps::wake_queue(),
                    after_renewal: Some(
                        FollowUps::settle(&space)
                            .and(FollowUps::call(Call::LaunchFailed(space, "error".into())))
                    ),
                }
            );
            assert_eq!(fail_start(tx, &opened, "error")?, FailureEffects::default());
            assert_eq!(
                fail_start(tx, &"launch".into(), "error")?,
                FailureEffects {
                    before_renewal: FollowUps::wake_queue(),
                    after_renewal: Some(FollowUps::notify(
                        Some(&"launch".into()),
                        shoal_protocol::alerts::AlertKind::QueueFailed,
                        "launch did not start from the agent queue: error".into()
                    )),
                }
            );
            Ok(())
        })
        .await
}
