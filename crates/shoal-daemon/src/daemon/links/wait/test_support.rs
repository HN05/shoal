use crate::forge::updates::SnapshotState;
use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_ids::space_ids::SpaceId;
use std::sync::LazyLock;

use crate::daemon::{Manager, links::pr::RegistrationKind};

static FORGE: LazyLock<shoal_forge::test_support::Server> =
    LazyLock::new(|| shoal_forge::test_support::Server::start(|_| (404, Vec::new(), Vec::new())));

pub(crate) fn item_url(path: &str) -> String {
    format!("http://{}/team/repo/{path}", FORGE.host)
}

pub(crate) fn snapshot(message: &str) -> Snapshot {
    let record = json!({"comments": {"one": {"fingerprint": message}}, "checks": {},
        "conflict": null, "errors": {}});
    (serde_json::from_value::<Snapshot>(record).unwrap()).with_state(Some(SnapshotState::Open))
}

pub(crate) async fn register_watch(manager: &Manager, id: &SpaceId, url: &str) {
    let id = id.clone();
    let registration = crate::daemon::links::pr::Registration {
        kind: RegistrationKind::Watch {
            urls: vec![url.parse().unwrap()],
            merged_head: None,
        },
        error: None,
    };
    manager
        .store
        .write(move |db| {
            shoal_links::pr::store_registration(db, &id, Some(&registration));
            Ok(())
        })
        .await
        .unwrap();
}

pub async fn comment_on_watched_pr(manager: &Manager, id: &SpaceId) {
    let pr = item_url("pulls/1");
    register_watch(manager, id, &pr).await;
    poll_watched(manager, id, &pr, snapshot("Please rebase")).await;
}

#[cfg(feature = "test-support")]
pub async fn conflict_on_watched_pr(manager: &Manager, id: &SpaceId) {
    let pr = item_url("pulls/1");
    register_watch(manager, id, &pr).await;
    for (base, conflict) in [('b', false), ('c', true), ('c', true)] {
        poll_watched(manager, id, &pr, pr_at(base, conflict)).await;
    }
}

#[cfg(feature = "test-support")]
fn pr_at(base: char, conflict: bool) -> Snapshot {
    let (head, base) = ("a".repeat(40), base.to_string().repeat(40));
    serde_json::from_value(json!({
        "comments": {}, "checks": {}, "state": "open", "errors": {},
        "head": head, "base": base, "conflict": conflict,
        "conflict_at": {"head": head, "base": base},
    }))
    .unwrap()
}

pub(crate) async fn poll_watched(manager: &Manager, id: &SpaceId, url: &str, snapshot: Snapshot) {
    let observed = vec![(url.to_owned(), snapshot)];
    let start = manager.links.poll_start();
    (manager.links)
        .record_background_activity(manager, id, observed.clone())
        .await
        .map(drop)
        .unwrap();
    (manager.links)
        .queue_background_updates(manager, id, observed, start)
        .await
        .unwrap();
}

#[cfg(test)]
pub(crate) async fn relate_pr(manager: &Manager, id: &SpaceId, url: &str) {
    use shoal_protocol::model::{LinkedItem, Relation};
    let pr = LinkedItem {
        url: url.parse().unwrap(),
        title: None,
    };
    manager
        .links
        .record_items(id, vec![(Relation::Related, pr)])
        .await
        .unwrap();
}
