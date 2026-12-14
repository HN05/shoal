use shoal_daemon_base::claims::ClaimKind;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use serde_json::json;
use shoal_core::test_support::{git, global_config, repository};
use shoal_forge::test_support::Server;
use shoal_forge_types::{
    items::{link::Selection, reference::ItemRef},
    updates::{SnapshotState, Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_protocol::{model::Actor, space_names::SpaceSelector, state::WorkspaceState};
use shoal_store::Store;

use super::{Start, Starting, start_followed};
use crate::{
    Links,
    stand_in::{StandIn, StandInRecords, record, service_over, tree::Apart},
    wait::branch_report::BranchReport,
};

/// A Forgejo serving issue 3 of `team/repo` with as many comments by `dev`
/// as `comments` holds.
fn issue_forge(comments: Arc<AtomicUsize>) -> Server {
    Server::start(move |request| {
        let path = request.line.split_whitespace().nth(1).unwrap_or_default();
        let body = match path.split('?').next() {
            Some("/api/v1/repos/team/repo/issues/3") => {
                json!({"number": 3, "title": "Fix", "state": "open", "body": "The report"})
            }
            Some("/api/v1/repos/team/repo/issues/3/comments") => {
                let count = comments.load(Ordering::SeqCst);
                (1..=count)
                    .map(|id| json!({"id": id, "user": {"login": "dev"}, "body": format!("{id}")}))
                    .collect()
            }
            Some("/api/v1/repos/team/repo/issues/3/dependencies")
            | Some("/api/v1/repos/team/repo/issues/3/blocks") => json!([]),
            Some("/api/v1/user") => json!({"login": "worker"}),
            Some(path) if path.ends_with("/reactions") => json!([]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

/// A workspace of a repository on `forge`, the URL of its issue 3, and the
/// links' service over a stand-in daemon with the workspace.
struct Served {
    _root: tempfile::TempDir,
    store: Store,
    links: Arc<Links>,
    daemon: StandIn,
    workspace: SpaceId,
    issue: ItemRef,
}

async fn served(forge: &Server) -> Served {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let host = forge.host.clone();
    let config = format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"u\"\n");
    let path = repository(root.path(), "repo");
    let origin = format!("http://{host}/team/repo");
    git(&path, &["remote", "add", "origin", &origin]);
    let workspace = shoal_protocol::test_support::workspace("workspace", "repo", "fix", &path);
    record(&store, &workspace).await;
    // Acknowledging a delivery reaches the spaces that received it.
    let records = StandInRecords {
        tree: Box::new(Apart),
        ..StandInRecords::default()
    };
    let links = service_over(root.path(), store.clone(), &config, records);
    let daemon = StandIn {
        workspaces: vec![workspace.clone()],
        config: Some(global_config(&config)),
        ..StandIn::default()
    };
    Served {
        _root: root,
        store,
        links,
        daemon,
        workspace: workspace.id,
        issue: format!("{origin}/issues/3").parse().unwrap(),
    }
}

impl Served {
    /// Record a poll of the issue that started at `observed_at` on the
    /// workspace's cursor, returning the updates its watch reports.
    async fn poll(&self, observed_at: UnixTime) -> Vec<Update> {
        let all = Selection::default();
        let read = self
            .links
            .item_activity(vec![self.issue.clone().into()], &all);
        let read = read.await.unwrap();
        let start = self.links.poll_start_at(observed_at);
        let report = BranchReport::Conflicts;
        let recorded =
            (self.links).record_observed(&self.daemon, &self.workspace, read, &all, report, start);
        recorded.await.unwrap()
    }

    /// The workspace's activity on the issue still to deliver.
    async fn pending(&self) -> Vec<Update> {
        let urls = [self.issue.to_string()];
        self.links
            .pending_activity(&self.workspace, &urls)
            .await
            .unwrap()
    }

    /// Acknowledge `updates` as their watch's delivery does.
    async fn acknowledge(&self, updates: Vec<Update>) {
        let deliveries = updates.into_iter().map(|update| update.delivery).collect();
        let space = SpaceSelector::id(&self.workspace);
        let acknowledged = self
            .links
            .acknowledge_pr_updates(&self.daemon, &space, deliveries);
        acknowledged.await.unwrap();
    }

    /// Restart the workspace's watches as an agent's new session does,
    /// without a stop.
    async fn restart(&self) {
        let (_stop, stopped) = tokio::sync::watch::channel(false);
        let restarted = self
            .links
            .restart_watches(&self.daemon, &self.workspace, stopped);
        restarted.await.unwrap();
    }

    /// Link the issue as assigned in the store, as an earlier link did.
    async fn link_in_store(&self) {
        let (id, url) = (self.workspace.clone(), self.issue.to_string());
        let linked = self.store.write(move |db| {
            crate::issue::details::link(db, &id, &url);
            Ok(())
        });
        linked.await.unwrap();
    }

    /// Put the workspace in `state`, in the store and as the daemon sees it.
    async fn set_state(&mut self, state: WorkspaceState) {
        let id = self.workspace.clone();
        let set = (self.store)
            .write(move |db| shoal_store::test_support::lifecycles::put_workspace(db, &id, state));
        set.await.unwrap();
        self.daemon.workspaces[0].state = state;
    }
}

#[tokio::test]
async fn linking_an_issue_takes_its_comments_as_seen() {
    let comments = Arc::new(AtomicUsize::new(2));
    let forge = issue_forge(comments.clone());
    let mut served = served(&forge).await;
    // A workspace links its issue while it is set up.
    served.set_state(WorkspaceState::Preparing).await;
    let space = SpaceSelector::id(&served.workspace);
    let input = served.issue.to_string().parse().unwrap();
    let assignment = crate::issue::Assignment::sole(Actor::Agent);
    let linked = (served.links).set_issue(&served.daemon, &space, &input, assignment);
    linked.await.unwrap();
    served.set_state(WorkspaceState::Ready).await;
    assert!(served.pending().await.is_empty());
    let unchanged = served.poll(UnixTime::MAX).await;
    assert!(unchanged.is_empty(), "{unchanged:?}");

    comments.store(3, Ordering::SeqCst);
    let later = served.poll(UnixTime::MAX).await;
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].message.starts_with("1 new comment from dev;"));
}

#[tokio::test]
async fn an_agents_new_issue_arrives_whole_then_only_later_changes_arrive() {
    let comments = Arc::new(AtomicUsize::new(1));
    let forge = issue_forge(comments.clone());
    let served = served(&forge).await;
    served
        .daemon
        .agents
        .lock()
        .unwrap()
        .insert(served.workspace.clone());
    let space = SpaceSelector::id(&served.workspace);
    let input = served.issue.clone().into();
    let link = || {
        served.links.set_issue(
            &served.daemon,
            &space,
            &input,
            crate::issue::Assignment::sole(Actor::User),
        )
    };
    link().await.unwrap();
    let updates = served.pending().await;
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Assigned);
    let text = &updates[0].message;
    for part in ["i3: Fix", "The report", "dev", "whole issue"] {
        assert!(text.contains(part), "{text}");
    }
    served.acknowledge(updates).await;
    link().await.unwrap();
    let pending = served.pending().await;
    assert!(pending.is_empty(), "{pending:?}");
    comments.store(2, Ordering::SeqCst);
    let later = served.poll(UnixTime::MAX).await;
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(later[0].kind, UpdateKind::Comment);
    assert!(later[0].message.contains("1 new comment"), "{later:?}");
}

#[tokio::test]
async fn a_restart_drops_the_comments_queued_before_it() {
    let comments = Arc::new(AtomicUsize::new(2));
    let forge = issue_forge(comments.clone());
    let served = served(&forge).await;
    served.link_in_store().await;
    // A poll before the agent starts queues the issue's comments for it.
    let queued = served.poll(UnixTime::now()).await;
    assert_eq!(queued.len(), 1, "{queued:?}");

    served.restart().await;
    assert!(served.pending().await.is_empty());

    comments.store(3, Ordering::SeqCst);
    let later = served.poll(UnixTime::MAX).await;
    assert_eq!(later.len(), 1, "{later:?}");
    assert_eq!(later[0].kind, UpdateKind::Comment);
    assert!(later[0].message.starts_with("1 new comment from dev;"));
}

#[tokio::test]
async fn a_poll_that_began_before_a_restart_is_dropped_when_it_finishes() {
    let comments = Arc::new(AtomicUsize::new(1));
    let forge = issue_forge(comments.clone());
    let served = served(&forge).await;
    served.link_in_store().await;
    served.poll(UnixTime::now()).await;
    served.acknowledge(served.pending().await).await;
    // A poll reads the issue with one comment, then a restart reads it with
    // two, all within one second, before the poll records its read.
    let all = Selection::default();
    let early = served.links.poll_start();
    let stale = (served.links).item_activity(vec![served.issue.clone().into()], &all);
    let stale = stale.await.unwrap();
    comments.store(2, Ordering::SeqCst);
    served.restart().await;
    let report = BranchReport::Conflicts;
    let late = (served.links).record_observed(
        &served.daemon,
        &served.workspace,
        stale,
        &all,
        report,
        early,
    );
    assert!(late.await.unwrap().is_empty());

    comments.store(3, Ordering::SeqCst);
    let later = served.poll(UnixTime::MAX).await;
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].message.starts_with("1 new comment from dev;"));
}

/// A Forgejo serving issue 3 of `team/repo` without comments, closed once
/// `closed` is set, whose next read of the issue after `hold` is set waits,
/// answering as the issue was when it arrived, until `hold` is cleared.
fn held_issue_forge(closed: Arc<AtomicBool>, hold: Arc<(Mutex<Hold>, Condvar)>) -> Server {
    Server::start(move |request| {
        let path = request.line.split_whitespace().nth(1).unwrap_or_default();
        let body = match path.split('?').next() {
            Some("/api/v1/repos/team/repo/issues/3") => {
                let state = if closed.load(Ordering::SeqCst) {
                    "closed"
                } else {
                    "open"
                };
                let body = json!({"number": 3, "title": "Fix", "state": state});
                let (held, released) = &*hold;
                let mut held = held.lock().unwrap();
                if *held == Hold::Next {
                    *held = Hold::Arrived;
                    released.notify_all();
                    let guard = std::time::Duration::from_secs(60);
                    let _ = released.wait_timeout_while(held, guard, |held| *held == Hold::Arrived);
                }
                body
            }
            Some(
                "/api/v1/repos/team/repo/issues/3/comments"
                | "/api/v1/repos/team/repo/issues/3/dependencies",
            ) => json!([]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

/// Where the forge's held read of the issue is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    None,
    Next,
    Arrived,
}

#[tokio::test(flavor = "multi_thread")]
async fn a_poll_that_reads_after_a_restart_records_after_it() {
    let closed = Arc::new(AtomicBool::new(false));
    let hold = Arc::new((Mutex::new(Hold::None), Condvar::new()));
    let forge = held_issue_forge(closed.clone(), hold.clone());
    let served = served(&forge).await;
    served.link_in_store().await;
    assert!(served.poll(UnixTime::now()).await.is_empty());

    // The restart reads the issue open, and its read waits. It runs
    // beside the test's steps in this task, so its future need not be
    // `Send`, which rustc proves past its default recursion limit.
    *hold.0.lock().unwrap() = Hold::Next;
    let restarting = served.restart();
    let polling = async {
        restart_read_arrived(hold.clone()).await;
        // No poll records the issue while the restart reads it.
        let claimed = (served.links.claims)
            .is_claimed(ClaimKind::SpaceItems, served.workspace.as_str())
            .await;
        assert!(claimed.unwrap(), "the restart claims the space's items");
        // A poll that begins afterwards reads the issue closed.
        closed.store(true, Ordering::SeqCst);
        let polling = served.poll(UnixTime::now());
        let released = async {
            *hold.0.lock().unwrap() = Hold::None;
            hold.1.notify_all();
        };
        tokio::join!(polling, released).0
    };
    let ((), updates) = tokio::join!(restarting, polling);
    let kinds: Vec<_> = updates.iter().map(|update| update.kind).collect();
    assert_eq!(kinds, [UpdateKind::Closed]);
    // Nothing reports the issue open again.
    served.acknowledge(updates).await;
    let pending = served.pending().await;
    assert!(pending.is_empty(), "{pending:?}");
    assert!(served.poll(UnixTime::now()).await.is_empty());
}

/// Wait until the forge holds the read that `hold` set it to hold.
async fn restart_read_arrived(hold: Arc<(Mutex<Hold>, Condvar)>) {
    tokio::task::spawn_blocking(move || {
        let (held, released) = &*hold;
        let guard = std::time::Duration::from_secs(60);
        let held = held.lock().unwrap();
        let held = released.wait_timeout_while(held, guard, |held| *held != Hold::Arrived);
        assert!(
            *held.unwrap().0 == Hold::Arrived,
            "the restart's read never arrived"
        );
    })
    .await
    .unwrap();
}

/// The follow-ups of starting every watch of a workspace that links issue 3
/// from a read of it, with `queued` already queued on its cursor.
fn start_after(queued: Option<Update>) -> crate::follow_ups::FollowUps {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (id, url) = (SpaceId::from("workspace"), ISSUE.to_owned());
    shoal_store::test_support::seeds::ready_workspace(tx, "repo", id.as_str(), "fix").unwrap();
    crate::issue::details::link(tx, &id, &url);
    if let Some(update) = queued {
        drop(crate::wait::changes::queue_update(tx, &id, update).unwrap());
    }
    let starting = Starting {
        read_at: UnixTime::now(),
        start: Start::Every,
        merges: None,
    };
    let reads = vec![(url, shoal_forge::updates::Snapshot::default())];
    let records = StandInRecords::default();
    let (_, follow_ups) = start_followed(&records, tx, &id, reads, &starting).unwrap();
    follow_ups
}

const ISSUE: &str = "https://forge.example/team/repo/issues/3";

#[test]
fn a_watch_start_that_keeps_a_queued_condition_wakes_the_watches() {
    let conflict = Update {
        url: ISSUE.into(),
        kind: UpdateKind::MergeConflict,
        message: "conflicts with main".into(),
        delivery: "delivery".into(),
        check: None,
        workspace: None,
    };
    let follow_ups = start_after(Some(conflict));
    let woken = crate::follow_ups::FollowUps::wake(shoal_daemon_base::signals::Wake::ItemUpdates);
    assert_eq!(follow_ups, woken);
}

#[test]
fn a_watch_start_that_queues_nothing_wakes_nothing() {
    assert_eq!(start_after(None), Default::default());
}

#[test]
fn a_skipped_start_of_an_item_watched_before_its_link_starts_its_baseline() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (id, url) = (SpaceId::from("workspace"), ISSUE.to_owned());
    shoal_store::test_support::seeds::ready_workspace(tx, "repo", id.as_str(), "fix").unwrap();
    crate::issue::details::link(tx, &id, &url);
    let open = serde_json::from_value::<shoal_forge::updates::Snapshot>(json!({
        "kind": "issue", "comments": {}, "checks": {}, "conflict": null, "errors": {},
    }))
    .unwrap()
    .with_state(Some(SnapshotState::Open));
    // An explicit watch read the issue before the space linked it.
    let mut watched = shoal_forge::updates::WatchRecord::default();
    watched.snapshot = open.clone();
    crate::wait::cursor::save_cursor_record(tx, &id, &url, &watched).unwrap();
    let starting = Starting {
        read_at: UnixTime::now(),
        start: Start::Unread,
        merges: None,
    };
    let records = StandInRecords::default();
    let reads = vec![(url.clone(), open)];
    let (started, _) = start_followed(&records, tx, &id, reads, &starting).unwrap();
    assert!(started.watches.is_empty(), "{started:?}");
    assert_eq!(
        started.baselines,
        std::slice::from_ref(&url),
        "its baseline is guarded"
    );
    let baseline = crate::wait::followed::observed_item(&tx.state(), &id, &url);
    assert_eq!(
        baseline.and_then(|baseline| baseline.state()),
        Some(SnapshotState::Open)
    );
}
