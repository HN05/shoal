use shoal_daemon_base::callers::reach::Question;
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
use shoal_protocol::model::ReadWorktree;

fn pooled(id: &str) -> Listed {
    serde_json::from_value(serde_json::json!({
        "machine": "hub", "id": id, "number": 7, "name": id, "status": "queued",
        "pooled": true, "parent": null, "reported_at": 0,
    }))
    .unwrap()
}

/// The repositories a caller sees elsewhere carry none of the pool's
/// spaces, which a scoped caller reaches only by its scope.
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

/// A reader sees the worktrees it reads outside its scope, and a read
/// space removed since its relation was read leaves the listing whole.
#[tokio::test]
async fn a_reader_s_listing_leaves_out_a_read_space_removed_meanwhile() {
    let fixture = Fixture::in_no_hub(|_| {}).await;
    let read = fixture.workspace("audit", None).await;
    let reader = fixture.chat("reader", "chat", None, None).await;
    let worktree = |id: SpaceId, name: &str| ReadWorktree {
        id,
        number: shoal_ids::space_ids::SpaceNumber::new(99),
        name: name.into(),
        path: read.path.clone(),
    };
    fixture.reads(&reader.id, worktree(read.id.clone(), "audit"));
    fixture.reads(
        &reader.id,
        worktree(SpaceId::from("gone".to_owned()), "gone"),
    );
    let caller = Caller::of_space(reader.id.clone());
    let seen = (fixture.coordination)
        .visible_spaces(&*fixture.daemon, &caller, Question::Control)
        .await
        .unwrap();
    let seen: Vec<_> = seen.iter().map(|space| &space.id).collect();
    assert_eq!(seen, [&reader.id, &read.id]);
}

/// An agent queue that holds the entries a test puts in it.
#[derive(Clone, Default)]
struct Holding(Arc<Mutex<Vec<QueueEntry>>>);

impl Queue for Holding {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        let entries = self.0.lock().unwrap().clone();
        Box::pin(async move { Ok(entries) })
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

/// The entry `id` of the `kind` that starts in `space`.
fn entry_in(id: &str, kind: &str, space: &SpaceId) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": kind, "repository_id": "repo", "name": id,
        "agent": "claude", "issue_title": null, "state": "queued",
        "position": 1, "created_at": 0, "space_id": space,
    }))
    .unwrap()
}

/// A space acts on the commands its own `shoal run` queued, never on its
/// own agent's launch or restore, and on every entry of a space below.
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

/// A start that reopens a workspace takes only that workspace's launch, not
/// a command of the caller's own space it now reaches.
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

/// The chat `id`, below `parent` when it names one.
fn chat_below(id: &str, parent: Option<&str>) -> shoal_protocol::model::Space {
    let mut chat = shoal_protocol::test_support::chat(id, None, "chat", std::path::Path::new("/"));
    chat.parent = parent.map(|parent| shoal_protocol::model::SpaceRef {
        id: SpaceId::from(parent.to_owned()),
        name: parent.into(),
        worktree: None,
    });
    chat
}

/// A list of the spaces a caller reads leads with its own space, then the
/// spaces below it at any depth, then the rest, each part in its order.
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
