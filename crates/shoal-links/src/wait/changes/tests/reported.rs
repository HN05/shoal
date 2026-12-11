use std::time::Duration;

use serde_json::{Value, json};
use shoal_forge::updates::{Edited, Snapshot};
use shoal_forge_types::{
    items::{item::ItemState, link::Selection},
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use crate::{
    stand_in::fixture::{Fixture, stored, unserved_item},
    wait::changes::{OwnChange, record_own_change},
};

/// A workspace that watches the PR `pr`.
async fn watching(pr: &str) -> (Fixture, SpaceId) {
    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "fix").await.id;
    fixture.watch(&id, pr).await;
    (fixture, id)
}

/// Record `change` as the workspace `id`'s own.
async fn change_own(fixture: &Fixture, id: &SpaceId, change: OwnChange<'static>) {
    let id = id.clone();
    let recorded = move |tx: &shoal_store::Write<'_>| record_own_change(tx, &id, change);
    fixture.store.write(recorded).await.unwrap();
}

#[tokio::test]
async fn own_changes_are_not_reported_back_to_the_workspace() {
    let pr: &'static str = unserved_item("pulls/1").leak();
    let (fixture, id) = watching(pr).await;
    let observe = |comments: Value, state: SnapshotState| {
        let comments: serde_json::Map<_, _> = (comments.as_object().into_iter().flatten())
            .map(|(key, fingerprint)| (key.clone(), json!({"fingerprint": fingerprint})))
            .collect();
        let read = json!({"comments": comments, "checks": {}, "conflict": null, "errors": {}});
        fixture.record_pr_activity(&id, vec![(pr.into(), stored(state, read))])
    };
    let first = observe(json!({"discussion:1": "theirs"}), SnapshotState::Open);
    let first = first.await.unwrap();
    fixture.acknowledge(&id, &first[..1]).await;
    let closed = OwnChange {
        url: pr,
        authored: vec!["discussion:2".into()],
        state: Some(ItemState::Closed),
        edited: Edited::default(),
    };
    change_own(&fixture, &id, closed).await;
    // A poll that read the item before the agent closed it records its
    // comments, but not its stale state.
    let stale = stored(
        SnapshotState::Open,
        json!({"comments": {"discussion:1": {"fingerprint": "theirs"}},
            "checks": {}, "conflict": null, "errors": {}}),
    );
    let all = Selection::default();
    let before = fixture.record_activity_at(&id, vec![(pr.into(), stale)], &all, UnixTime::EPOCH);
    assert!(before.await.unwrap().is_empty());
    let own = json!({"discussion:1": "theirs", "discussion:2": "mine"});
    assert!(
        observe(own, SnapshotState::Closed)
            .await
            .unwrap()
            .is_empty()
    );
    let next = json!({"discussion:1": "theirs", "discussion:2": "mine", "discussion:3": "new"});
    let updates = observe(next, SnapshotState::Closed).await.unwrap();
    let kinds: Vec<_> = updates.iter().map(|update| update.kind).collect();
    assert_eq!(kinds, [UpdateKind::Comment]);
}

#[tokio::test]
async fn edits_are_reported_except_the_workspaces_own() {
    let pr: &'static str = unserved_item("pulls/1").leak();
    let (fixture, id) = watching(pr).await;
    let snapshot = |base: &str, labels: Value| -> Snapshot {
        stored(
            SnapshotState::Open,
            json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
                "details": {"title": "Fix", "body": "", "labels": labels, "assignees": [],
                    "draft": false, "base": base}}),
        )
    };
    let all = Selection::default();
    let observe = |snapshot: Snapshot, at: UnixTime| {
        fixture.record_activity_at(&id, vec![(pr.into(), snapshot)], &all, at)
    };
    let now = UnixTime::now();
    let first = observe(snapshot("feature", json!([])), now);
    assert!(first.await.unwrap().is_empty());
    let retargeted = OwnChange {
        url: pr,
        authored: Vec::new(),
        state: None,
        edited: Edited::retarget(&"feature".into(), &"main".into()),
    };
    change_own(&fixture, &id, retargeted).await;
    // A poll that read the PR before Shoal retargeted it does not report
    // the old base, and the one after does not report the new one.
    let stale = observe(snapshot("feature", json!([])), UnixTime::EPOCH);
    assert!(stale.await.unwrap().is_empty());
    let later = UnixTime::now() + Duration::from_secs(1);
    let retargeted = observe(snapshot("main", json!([])), later);
    assert!(retargeted.await.unwrap().is_empty());
    let labelled = observe(snapshot("main", json!(["bug"])), later)
        .await
        .unwrap();
    let [edited] = labelled.as_slice() else {
        panic!("{labelled:?}");
    };
    assert_eq!(edited.kind, UpdateKind::Edited);
    assert!(edited.message.contains("bug"), "{}", edited.message);
}
