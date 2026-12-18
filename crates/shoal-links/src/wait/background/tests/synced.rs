use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use shoal_forge::updates::ReviewSync;
use shoal_forge_types::{numbers::CommentId, updates::UpdateKind};

use crate::stand_in::fixture::Fixture;

const AGENT: &str = "shoal-bot";

fn line(id: u64, path: &str, author: &str) -> Value {
    json!({"id": id, "path": path, "position": 2, "body": "", "user": {"login": author}})
}

/// An open PR whose agent account's review holds a finding on `a.rs` and a
/// thread on `b.rs`; once `replied`, Ann replied to the finding, Bob in
/// the thread, Ann reviewed it and Lee commented on it.
fn reviewed_pr_forge(replied: Arc<AtomicBool>) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let replied = replied.load(Ordering::SeqCst);
        let own = json!({"id": 4, "state": "COMMENT", "body": "", "comments_count": 2,
            "user": {"login": AGENT}});
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/pulls/1" => json!({
                "number": 1, "title": "Fix", "state": "open",
                "head": {"ref": "fix", "sha": "head"}, "base": {"ref": "main"}
            }),
            "GET /api/v1/repos/team/repo/issues/1/comments" if replied => {
                json!([{"id": 2, "body": "Follow up", "user": {"login": "lee"}}])
            }
            "GET /api/v1/repos/team/repo/issues/1/comments" => json!([]),
            "GET /api/v1/repos/team/repo/pulls/1/reviews" if replied => json!([own,
                {"id": 3, "state": "REQUEST_CHANGES", "body": "Rename it", "comments_count": 1,
                    "user": {"login": "ann"}}]),
            "GET /api/v1/repos/team/repo/pulls/1/reviews" => json!([own]),
            "GET /api/v1/repos/team/repo/pulls/1/reviews/3/comments" => {
                json!([line(30, "c.rs", "ann")])
            }
            "GET /api/v1/repos/team/repo/pulls/1/reviews/4/comments" if replied => json!([
                line(40, "a.rs", AGENT),
                line(41, "a.rs", "ann"),
                line(50, "b.rs", AGENT),
                line(51, "b.rs", "bob")
            ]),
            "GET /api/v1/repos/team/repo/pulls/1/reviews/4/comments" => {
                json!([line(40, "a.rs", AGENT), line(50, "b.rs", AGENT)])
            }
            "GET /api/v1/repos/team/repo/commits/head/status" => {
                json!({"total_count": 0, "statuses": []})
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

#[tokio::test]
async fn a_poll_leaves_out_the_review_activity_the_sync_delivers() {
    let replied = Arc::new(AtomicBool::new(false));
    let server = reviewed_pr_forge(replied.clone());
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.workspace("workspace", "fix").await.id;
    let synced = ReviewSync {
        agent: AGENT.into(),
        linked: BTreeSet::from([CommentId::new(40)]),
    };
    fixture.daemon.synced.insert(id.clone(), synced);
    fixture
        .watch(&id, &format!("http://{host}/team/repo/pulls/1"))
        .await;
    let poll = async || {
        fixture
            .links
            .poll_linked_item_activity(&fixture.daemon)
            .await
            .unwrap();
        fixture.pending_pr_activity(&id).await.unwrap()
    };
    let published = poll().await;
    fixture.acknowledge(&id, &published).await;

    replied.store(true, Ordering::SeqCst);
    let updates = poll().await;
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Comment);
    let message = &updates[0].message;
    assert!(
        message.starts_with("1 new comment from lee, 1 new inline comment from bob;"),
        "{message}"
    );
}
