use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use serde_json::json;
use shoal_forge::test_support::Server;
use shoal_forge_types::updates::UpdateKind;

use crate::stand_in::{StandInRecords, fixture::Fixture};

async fn poll(fixture: &Fixture, server: &Server) -> Vec<String> {
    let offset = server.received().len();
    fixture
        .links
        .poll_linked_item_activity(&fixture.daemon)
        .await
        .unwrap();
    server
        .received()
        .into_iter()
        .skip(offset)
        .map(|r| {
            r.line
                .strip_prefix("GET /api/v1/repos/team/repo/")
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn unchanged_pr_reads_only_pending_checks_and_restarts_with_a_full_read() {
    let attempts = AtomicUsize::new(0);
    let lists = AtomicUsize::new(0);
    let server = Server::start(move |request| {
        let pull = json!({"number":1,"title":"Fix","state":"open","mergeable":true,
            "head":{"ref":"topic","sha":"abc","repo":{"full_name":"team/repo"}},"base":{"ref":"main","sha":"base"}});
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/actions/runs" => {
                if lists.fetch_add(1, Ordering::SeqCst) < 2 {
                    json!({"workflow_runs":[]})
                } else {
                    json!({"workflow_runs":[{"id":4,"index_in_repo":4,"commit_sha":"abc","status":"running"}]})
                }
            }
            "GET /api/v1/repos/team/repo/pulls" => json!([pull]),
            "GET /api/v1/repos/team/repo/pulls/1" => pull,
            "GET /api/v1/repos/team/repo/commits/abc/status" => {
                let status = if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    "pending"
                } else {
                    "success"
                };
                json!({"statuses":[{"context":"build","status":status}],"total_count":1})
            }
            _ => json!([]),
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let id = fixture.workspace("worker", "topic").await.id;
    let url = format!("http://{host}/team/repo/pulls/1");
    fixture.watch(&id, &url).await;
    let item_reads = |requests: Vec<String>| {
        let mut reads: Vec<_> = requests
            .into_iter()
            .filter(|r| {
                r.starts_with("commits/") || r.starts_with("pulls/1") || r.starts_with("issues/1")
            })
            .collect();
        reads.sort();
        reads
    };
    let first = item_reads(poll(&fixture, &server).await);
    assert_eq!(first.len(), 4, "{first:?}");
    let pending = item_reads(poll(&fixture, &server).await);
    assert_eq!(pending, ["commits/abc/status?limit=50"]);
    let updates = fixture
        .links
        .pending_activity(&id, std::slice::from_ref(&url))
        .await
        .unwrap();
    assert!(
        updates
            .iter()
            .any(|update| update.kind == UpdateKind::CiCompleted),
        "{updates:?}"
    );
    let settled = item_reads(poll(&fixture, &server).await);
    assert!(settled.is_empty(), "{settled:?}");
    let rerun = item_reads(poll(&fixture, &server).await);
    assert_eq!(rerun, ["commits/abc/status?limit=50"]);
    fixture
        .links
        .poll_history
        .changed_checks(url.parse().unwrap());
    let local = item_reads(poll(&fixture, &server).await);
    assert_eq!(local, ["commits/abc/status?limit=50"]);
    fixture
        .restart(StandInRecords {
            tree: Box::new(crate::stand_in::tree::Apart),
            ..StandInRecords::default()
        })
        .await;
    assert_eq!(item_reads(poll(&fixture, &server).await), first);
}

#[tokio::test]
async fn one_list_serves_two_issues_and_a_failed_list_reads_both() {
    let phase = Arc::new(AtomicUsize::new(0));
    let during = phase.clone();
    let server = Server::start(move |request| {
        let phase = during.load(Ordering::SeqCst);
        let line = &request.line;
        let issue = |number, edited| {
            let title = if edited { "Edited" } else { "Fix" };
            json!({"number":number,"title":title,"state":"open","comments":0})
        };
        let body = if line.contains("issues?state=all&since=") {
            if phase == 3 {
                return (400, vec![], vec![]);
            }
            json!([{"number":2,"updated_at":"2026-12-10T20:00:00Z"}])
        } else if line.contains("issues?state=all&sort=latest") {
            json!([issue(1, phase >= 5), issue(2, phase >= 5)])
        } else if line.contains("issues/comments?since=") && phase == 2 {
            json!([{"id":7,"issue_url":"https://forge/team/repo/issues/1","updated_at":"2026-12-10T20:01:00Z"}])
        } else if line.ends_with("/issues/1") || line.ends_with("/issues/2") {
            issue(if line.ends_with("/1") { 1 } else { 2 }, phase >= 4)
        } else {
            json!([])
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let id = fixture.workspace("worker", "topic").await.id;
    let repo = format!("http://{host}/team/repo");
    let first: shoal_forge_types::items::reference::ItemRef =
        format!("{repo}/issues/1").parse().unwrap();
    fixture
        .store
        .write(move |tx| {
            for number in 1..=2 {
                crate::issue::details::link(tx, &id, &format!("{repo}/issues/{number}"));
            }
            Ok(())
        })
        .await
        .unwrap();
    for (i, expected) in [vec![1, 2], vec![2], vec![1], vec![1, 2], vec![1, 2], vec![]]
        .into_iter()
        .enumerate()
    {
        phase.store(i, Ordering::SeqCst);
        if i == 4 {
            let reads = fixture.links.complete_reads(vec![first.clone()]).await;
            assert_eq!(reads[0].1.title(), Some("Edited"));
        }
        let requests = poll(&fixture, &server).await;
        let read: Vec<_> = (1..=2)
            .filter(|n| requests.contains(&format!("issues/{n}")))
            .collect();
        assert_eq!(read, expected, "{requests:?}");
        if i > 0 {
            assert_eq!(
                requests
                    .iter()
                    .filter(|line| line.starts_with("issues?state=all&since="))
                    .count(),
                1,
                "{requests:?}"
            );
        }
    }
}

#[tokio::test]
async fn merged_pr_refreshes_pending_checks_without_rereading_the_discussion() {
    let attempts = AtomicUsize::new(0);
    let server = Server::start(move |request| {
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/issues" if request.line.contains("sort=latest") => {
                json!([{"number":1,"title":"Fix","state":"closed","pull_request":{"merged":true},"comments":0}])
            }
            "GET /api/v1/repos/team/repo/pulls/1" => json!({
                "number":1,"title":"Fix","state":"closed","merged":true,
                "head":{"ref":"topic","sha":"abc","repo":{"full_name":"team/repo"}},"base":{"ref":"main","sha":"base"}
            }),
            "GET /api/v1/repos/team/repo/commits/abc/status" => {
                let status = if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    "pending"
                } else {
                    "success"
                };
                json!({"statuses":[{"context":"build","status":status}],"total_count":1})
            }
            _ => json!([]),
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    fixture
        .watch(&id, &format!("http://{host}/team/repo/pulls/1"))
        .await;
    poll(&fixture, &server).await;
    let merge = fixture.pending_pr_activity(&id).await.unwrap();
    fixture.acknowledge(&id, &merge).await;
    let requests = poll(&fixture, &server).await;
    assert!(
        !requests
            .iter()
            .any(|path| path.starts_with("pulls/1") || path.starts_with("issues/1")),
        "{requests:?}"
    );
    let updates = fixture.pending_pr_activity(&id).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::CiCompleted);
}

#[tokio::test]
async fn a_deleted_comment_on_a_merged_pr_reaches_the_watching_chat() {
    let count = Arc::new(AtomicUsize::new(1));
    let visible = count.clone();
    let server = Server::start(move |request| {
        let comments = visible.load(Ordering::SeqCst);
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/issues" if request.line.contains("sort=latest") => {
                json!([{"number":1,"title":"Fix","state":"closed","pull_request":{"merged":true},"comments":comments}])
            }
            "GET /api/v1/repos/team/repo/pulls/1" => json!({
                "number":1,"title":"Fix","state":"closed","merged":true,"comments":comments,
                "head":{"ref":"topic","sha":"abc"},"base":{"ref":"main"}
            }),
            "GET /api/v1/repos/team/repo/issues/1/comments" if comments > 0 => {
                json!([{"id":7,"body":"Follow up","user":{"login":"lee"}}])
            }
            "GET /api/v1/repos/team/repo/commits/abc/status" => {
                json!({"statuses":[],"total_count":0})
            }
            _ => json!([]),
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    fixture
        .watch(&id, &format!("http://{host}/team/repo/pulls/1"))
        .await;
    poll(&fixture, &server).await;
    let merge = fixture.pending_pr_activity(&id).await.unwrap();
    fixture.acknowledge(&id, &merge).await;

    let unchanged = poll(&fixture, &server).await;
    assert!(
        !unchanged.iter().any(|path| path == "pulls/1"),
        "{unchanged:?}"
    );
    count.store(0, Ordering::SeqCst);
    poll(&fixture, &server).await;
    let updates = fixture.pending_pr_activity(&id).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Comment);
    assert!(
        updates[0].message.contains("deleted comment from lee"),
        "{updates:?}"
    );
}

#[tokio::test]
async fn a_deleted_issue_without_comments_reports_the_lookup_failure() {
    let reads = AtomicUsize::new(0);
    let server = Server::start(move |request| {
        let body = if request.line.ends_with("/issues/1") {
            if reads.fetch_add(1, Ordering::SeqCst) > 0 {
                return (404, vec![], vec![]);
            }
            json!({"number":1,"title":"Fix","state":"open"})
        } else {
            json!([])
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    let url = format!("http://{host}/team/repo/issues/1");
    let (owner, issue) = (id.clone(), url.clone());
    fixture
        .store
        .write(move |tx| {
            crate::issue::details::link(tx, &owner, &issue);
            Ok(())
        })
        .await
        .unwrap();
    poll(&fixture, &server).await;
    let second = poll(&fixture, &server).await;
    assert!(second.iter().any(|path| path == "issues/1"), "{second:?}");
    let updates = fixture.links.pending_activity(&id, &[url]).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::LookupFailed);
}

#[tokio::test]
async fn deleting_a_closed_merge_request_reports_a_lookup_failure() {
    let deleted = Arc::new(AtomicBool::new(false));
    let removed = deleted.clone();
    let server = Server::start(move |request| {
        let line = &request.line;
        let missing = removed.load(Ordering::SeqCst);
        let body = if line.ends_with("/merge_requests/1") {
            if missing {
                return (404, vec![], vec![]);
            }
            json!({"iid":1,"title":"Fix","state":"closed","source_branch":"topic",
                "target_branch":"main","user_notes_count":0})
        } else if line.ends_with("/approvals") {
            json!({"approved_by":[]})
        } else if line.contains("/merge_requests?scope=all&state=all") && !missing {
            json!([{"iid":1,"title":"Fix","state":"closed","source_branch":"topic",
                "target_branch":"main","user_notes_count":0}])
        } else {
            json!([])
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config = format!("[machine.forges.\"{host}\"]\ntype = \"gitlab\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    fixture
        .watch(&id, &format!("http://{host}/team/repo/-/merge_requests/1"))
        .await;
    let poll = async || {
        fixture
            .links
            .poll_linked_item_activity(&fixture.daemon)
            .await
            .unwrap()
    };
    poll().await;
    let closed = fixture.pending_pr_activity(&id).await.unwrap();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0].kind, UpdateKind::Closed);
    fixture.acknowledge(&id, &closed).await;
    poll().await;
    let requests = server.received();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.line.ends_with("/merge_requests/1"))
            .count(),
        1
    );
    deleted.store(true, Ordering::SeqCst);
    poll().await;
    let updates = fixture.pending_pr_activity(&id).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::LookupFailed);
}

#[tokio::test]
async fn a_label_rename_reaches_a_chat_even_when_the_issue_timestamp_stays_put() {
    let renamed = Arc::new(AtomicBool::new(false));
    let visible = renamed.clone();
    let server = Server::start(move |request| {
        let label = if visible.load(Ordering::SeqCst) {
            "ready"
        } else {
            "review"
        };
        let issue = json!({"number":1,"title":"Fix","state":"open","comments":0,
            "labels":[{"id":7,"name":label}],"updated_at":"2026-12-01T10:00:00Z"});
        let body = if request.line.ends_with("/issues/1") {
            issue
        } else if request.line.contains("issues?state=all&sort=latest") {
            json!([issue])
        } else {
            json!([])
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    let url = format!("http://{host}/team/repo/issues/1");
    let (owner, issue) = (id.clone(), url.clone());
    fixture
        .store
        .write(move |tx| {
            crate::issue::details::link(tx, &owner, &issue);
            Ok(())
        })
        .await
        .unwrap();
    poll(&fixture, &server).await;
    renamed.store(true, Ordering::SeqCst);
    poll(&fixture, &server).await;
    let updates = fixture.links.pending_activity(&id, &[url]).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Edited);
    assert!(updates[0].message.contains("ready"), "{updates:?}");
    let settled = poll(&fixture, &server).await;
    assert!(
        !settled.iter().any(|path| path == "issues/1"),
        "{settled:?}"
    );
}
