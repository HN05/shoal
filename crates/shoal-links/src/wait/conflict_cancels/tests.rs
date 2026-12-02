use std::sync::Arc;

use rusqlite::params;
use serde_json::json;
use shoal_core::test_support::{global_config, repository};
use shoal_forge::test_support::Server;
use shoal_forge_types::{backends::ForgeKind, items::link::LinkKind};
use shoal_protocol::{
    events::EventKind,
    links::pr::{Registration, RegistrationKind},
    model::{Relation, Workspace},
    test_support,
};
use shoal_store::Store;

use crate::{
    Links,
    space::LinkSpace,
    stand_in::{StandIn, StandInRecords, record, service_over},
};

/// The head of the conflicting PR.
const HEAD: &str = "1111111111111111111111111111111111111111";

/// A head the PR had before it was force-pushed.
const EARLIER: &str = "2222222222222222222222222222222222222222";

/// A workspace assigned an open PR that conflicts with its base, on a forge
/// that lists the PR's running, waiting and finished runs at its head, one
/// at an earlier head, and a running push run on the head's commit, with
/// `[ci] cancel_on_conflict` set to `cancel`.
struct Conflicting {
    _root: tempfile::TempDir,
    store: Store,
    links: Arc<Links>,
    daemon: StandIn,
    workspace: Workspace,
    server: Server,
}

async fn conflicting(cancel: bool, relation: Relation) -> Conflicting {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let path = repository(root.path(), "repo");
    let server = Server::start(move |request| {
        if request.line == "GET /api/v1/repos/team/repo/pulls/1" {
            let pull = json!({"number": 1, "title": "Fix", "state": "open", "mergeable": false,
                "head": {"ref": "topic", "sha": HEAD}, "base": {"ref": "main", "sha": "base"}});
            return (200, Vec::new(), pull.to_string().into());
        }
        if (request.line).starts_with("GET /api/v1/repos/team/repo/actions/runs?") {
            let pull_run = |id: u64, commit: &str, head: &str, status: &str| {
                let payload = json!({"pull_request": {"number": 1, "head": {"sha": head}}});
                json!({"id": id, "index_in_repo": id, "prettyref": "topic",
                    "workflow_id": "ci.yml", "commit_sha": commit, "status": status,
                    "event": "pull_request", "event_payload": payload.to_string()})
            };
            let push = json!({"id": 44, "index_in_repo": 44, "prettyref": "topic",
                "workflow_id": "ci.yml", "commit_sha": HEAD, "status": "running", "event": "push"});
            let listed = json!({"workflow_runs": [
                pull_run(41, HEAD, HEAD, "running"),
                pull_run(42, HEAD, HEAD, "waiting"),
                pull_run(43, HEAD, HEAD, "success"),
                push,
                // Forgejo keeps a force-pushed PR's earlier commit on the
                // run that checks the head.
                pull_run(45, EARLIER, HEAD, "running"),
                pull_run(46, EARLIER, EARLIER, "running"),
            ]});
            return (200, Vec::new(), listed.to_string().into());
        }
        if request.line.starts_with("POST ") {
            return (204, Vec::new(), Vec::new());
        }
        (404, Vec::new(), Vec::new())
    });
    let host = &server.host;
    shoal_forge_types::hosts::learn(host, ForgeKind::Forgejo);
    let config = format!(
        "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n\n\
         [ci]\ncancel_on_conflict = {cancel}\n"
    );
    let workspace = test_support::workspace("workspace", "repo", "topic", &path);
    record(&store, &workspace).await;
    let links = service_over(
        root.path(),
        store.clone(),
        &config,
        StandInRecords::default(),
    );
    let daemon = StandIn {
        workspaces: vec![workspace.clone()],
        repositories: vec![test_support::repository("repo", &path)],
        config: Some(global_config(&config)),
        ..StandIn::default()
    };
    let conflicting = Conflicting {
        _root: root,
        store,
        links,
        daemon,
        workspace,
        server,
    };
    match relation {
        Relation::Opened => conflicting.open().await,
        _ => conflicting.assign().await,
    }
    conflicting
}

impl Conflicting {
    /// Assign the workspace the PR, as its PR cleanup registration does.
    async fn assign(&self) {
        let id = self.workspace.id.clone();
        let pr = format!("http://{}/team/repo/pulls/1", self.server.host);
        let registration = Registration {
            kind: RegistrationKind::Watch {
                urls: vec![pr.parse().unwrap()],
                merged_head: None,
            },
            error: None,
        };
        let assigned = self.store.write(move |db| {
            db.execute(
                "INSERT INTO pr_cleanup(space_id,record) VALUES (?1,?2)",
                params![id, crate::pr::record::column(&registration)],
            )?;
            Ok(())
        });
        assigned.await.unwrap();
    }

    /// Link the PR to the workspace as opened, as one it opened another way.
    async fn open(&self) {
        let (id, links) = (self.workspace.id.clone(), self.links.clone());
        let pr = format!("http://{}/team/repo/pulls/1", self.server.host);
        let opened = self.store.write(move |db| {
            links.record(db, &id, Relation::Opened, LinkKind::Pr, &pr, Some("Fix"))
        });
        opened.await.unwrap();
    }

    /// Run the background poll of the workspace `times` times.
    async fn poll(&self, times: usize) {
        let space = LinkSpace::from(self.workspace.clone());
        for _ in 0..times {
            let polled = self.links.poll_space_item_activity(&self.daemon, &space);
            polled.await.unwrap();
        }
    }

    /// The runs the forge was asked to cancel.
    fn cancels(&self) -> Vec<String> {
        (self.server.received().into_iter())
            .map(|request| request.line)
            .filter(|line| line.starts_with("POST "))
            .collect()
    }

    /// How many cancels the workspace's log records.
    async fn logged(&self) -> i64 {
        let id = self.workspace.id.clone();
        let counted = self.store.read(move |db| {
            Ok(db.query_row(
                "SELECT count(*) FROM space_events WHERE space_id=?1 AND kind=?2",
                params![id, EventKind::CiCancelled],
                |row| row.get(0),
            )?)
        });
        counted.await.unwrap()
    }
}

#[tokio::test]
async fn a_reported_conflict_cancels_the_unfinished_runs_at_the_head_once() {
    let conflicting = conflicting(true, Relation::Assigned).await;
    // The first poll sees the conflict, the second confirms and reports it,
    // and the third sees nothing new.
    conflicting.poll(3).await;
    assert_eq!(
        conflicting.cancels(),
        [
            "POST /api/v1/repos/team/repo/actions/runs/41/cancel",
            "POST /api/v1/repos/team/repo/actions/runs/42/cancel",
            "POST /api/v1/repos/team/repo/actions/runs/45/cancel",
        ]
    );
    assert_eq!(conflicting.logged().await, 1);
}

#[tokio::test]
async fn a_reported_conflict_cancels_nothing_with_the_option_off() {
    let conflicting = conflicting(false, Relation::Assigned).await;
    conflicting.poll(2).await;
    assert!(conflicting.cancels().is_empty());
    assert_eq!(conflicting.logged().await, 0);
}

#[tokio::test]
async fn a_reported_conflict_of_a_pr_the_workspace_opened_cancels_its_runs() {
    let conflicting = conflicting(true, Relation::Opened).await;
    conflicting.poll(2).await;
    assert_eq!(conflicting.cancels().len(), 3);
    assert_eq!(conflicting.logged().await, 1);
}
