use shoal_daemon_base::callers::reach::{Need, Reading};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::hub::directory::{Directory, HubView, Listed};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Queue;
use crate::model::QueueEntry;
use crate::protocol::operations::WorkspaceStart;
use crate::scope::Caller;
use crate::stand_in::{Fixture, hub::Viewing};
use shoal_ids::space_ids::SpaceId;

fn pooled(id: &str) -> Listed {
    serde_json::from_value(serde_json::json!({
        "machine": "hub", "id": id, "number": 7, "name": id, "status": "queued",
        "pooled": true, "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
    }))
    .unwrap()
}

#[tokio::test]
async fn the_repositories_elsewhere_list_no_pooled_space() {
    let view = HubView {
        machine: "laptop".to_owned().into(),
        directory: Directory {
            pooled: vec![pooled("pooled")],
            ..Directory::default()
        },
        below_elsewhere: Vec::new(),
    };
    let fixture = Fixture::supplying(|daemon| daemon.hub = Box::new(Viewing(view))).await;
    let seen = (fixture.coordination)
        .visible_repositories_elsewhere(&*fixture.daemon, Caller::root())
        .await
        .unwrap()
        .unwrap();
    assert!(seen.directory.pooled.is_empty());
}

#[tokio::test]
async fn a_reader_s_listing_leaves_out_a_read_space_removed_meanwhile() {
    let fixture = Fixture::in_no_hub(|_| {}).await;
    let read = fixture.workspace("audit", None).await;
    let reader = fixture.chat("reader", "chat", None, None).await;
    fixture.reads(&reader.id, &read.id, &read.path);
    let gone = SpaceId::from("gone".to_owned());
    fixture.reads(&reader.id, &gone, &read.path);
    let caller = Caller::of_space(reader.id.clone());
    let seen = (fixture.coordination)
        .visible_spaces(
            &*fixture.daemon,
            &caller,
            Need::ReadControlled(Reading::Only),
        )
        .await
        .unwrap();
    let seen: Vec<_> = seen.iter().map(|space| &space.id).collect();
    assert_eq!(seen, [&reader.id, &read.id]);
}

#[derive(Clone, Default)]
struct Holding(Arc<Mutex<Vec<QueueEntry>>>);

impl Queue for Holding {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        let entries = self.0.lock().unwrap().clone();
        Box::pin(async move { Ok(entries) })
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        let mut entries = self.0.lock().unwrap().clone();
        entries.retain(|entry| entry.job.is_some());
        Ok(entries)
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::RunningBuild>>> {
        Absent.running_builds()
    }

    fn pool_bids(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::PoolBid>>> {
        Absent.pool_bids()
    }

    fn launch_parents(&self, _: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        HashMap::new()
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Absent.started_launch(entry)
    }
}

fn entry_in(id: &str, kind: &str, space: &SpaceId) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": kind, "repository_id": "repo", "name": id,
        "agent": "claude", "issue_title": null, "state": "queued",
        "position": 1, "created_at": 0, "space_id": space,
    }))
    .unwrap()
}

#[tokio::test]
async fn a_space_reaches_its_own_commands_but_not_its_own_agent_s_starts() {
    let queue = Holding::default();
    let held = queue.clone();
    let fixture = Fixture::in_no_hub(|daemon| daemon.queue = Box::new(held)).await;
    let own = fixture.workspace("own", None).await;
    let below = fixture.workspace("below", Some(&own.id)).await;
    *queue.0.lock().unwrap() = vec![
        entry_in("own-command", "command", &own.id),
        entry_in("own-launch", "launch", &own.id),
        entry_in("own-restore", "restore", &own.id),
        entry_in("below-restore", "restore", &below.id),
    ];
    let caller = Caller::of_space(own.id.clone());
    let reached = (fixture.coordination)
        .reachable_queue(&*fixture.daemon, &caller)
        .await
        .unwrap();
    let reached: Vec<&str> = reached.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(reached, ["own-command", "below-restore"]);
}

/// Reads the entries of CI jobs only.
struct Jobs(Vec<QueueEntry>);

impl Queue for Jobs {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Absent.queue_entries()
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        Ok(self.0.clone())
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::RunningBuild>>> {
        Absent.running_builds()
    }

    fn pool_bids(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::PoolBid>>> {
        Absent.pool_bids()
    }

    fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        Absent.launch_parents(entries)
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Absent.started_launch(entry)
    }
}

#[tokio::test]
async fn a_listing_shows_the_jobs_of_the_spaces_it_shows_without_ranking_the_queue() {
    let job = |space: &str, serves: &str| {
        let mut entry = entry_in(space, "job", &SpaceId::from(space));
        let job = serde_json::json!({
            "job": {"handle": space, "id": 1, "run": 2, "name": "rust", "labels": []},
            "run": {"url": "https://forge.example/team/repo/actions/runs/2", "commit": "abc",
                "trigger": "other"},
            "space_ids": [serves],
        });
        entry.job = Some(serde_json::from_value(job).unwrap());
        entry
    };
    let jobs = Jobs(vec![job("job-below", "below"), job("job-beside", "beside")]);
    let fixture = Fixture::in_no_hub(|daemon| daemon.queue = Box::new(jobs)).await;
    let own = fixture.workspace("own", None).await;
    fixture.workspace("below", Some(&own.id)).await;
    fixture.workspace("beside", None).await;
    let seen = (fixture.coordination)
        .visible_space_ids(&*fixture.daemon, &Caller::of_space(own.id), Need::Below)
        .await
        .unwrap()
        .expect("a scope that reaches only some spaces");
    assert!(seen.contains(&SpaceId::from("job-below")), "{seen:?}");
    assert!(!seen.contains(&SpaceId::from("job-beside")), "{seen:?}");
}

#[tokio::test]
async fn a_reopening_start_takes_no_command_as_its_launch() {
    let queue = Holding::default();
    let held = queue.clone();
    let fixture = Fixture::in_no_hub(|daemon| daemon.queue = Box::new(held)).await;
    let own = fixture.workspace("own", None).await;
    *queue.0.lock().unwrap() = vec![entry_in("own-command", "command", &own.id)];
    let caller = Caller::of_space(own.id.clone());
    let start = WorkspaceStart::Workspace(SpaceSelector::id(&own.id));
    let refused = (fixture.coordination)
        .ensure_own_launch(&*fixture.daemon, &caller, &"own-command".into(), &start)
        .await
        .unwrap_err();
    let refusal = format!("{refused:#}");
    assert!(refusal.contains("another launch's"), "{refusal}");
}

fn chat_below(id: &str, parent: Option<&str>) -> shoal_protocol::model::Space {
    let mut chat = shoal_protocol::test_support::chat(id, None, "chat", std::path::Path::new("/"));
    chat.parent = parent.map(|parent| shoal_protocol::model::SpaceRef {
        id: SpaceId::from(parent.to_owned()),
        name: parent.into(),
        worktree: None,
    });
    chat
}

#[test]
fn a_listing_puts_the_caller_s_own_subtree_first() {
    let mut spaces = vec![
        chat_below("other", None),
        chat_below("grandchild", Some("child")),
        chat_below("beside", Some("other")),
        chat_below("own", Some("other")),
        chat_below("child", Some("own")),
    ];
    super::own_subtree_first(&mut spaces, &SpaceId::from("own".to_owned()));
    let order: Vec<&str> = spaces.iter().map(|space| space.id.as_str()).collect();
    assert_eq!(order, ["own", "grandchild", "child", "other", "beside"]);
}
