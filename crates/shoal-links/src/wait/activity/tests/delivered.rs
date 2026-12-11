use shoal_forge_types::{
    items::link::{LinkKind, Selection},
    updates::{Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{links::pr::Action, space_names::SpaceSelector};

use crate::{
    stand_in::{
        StandInRecords,
        fixture::{Fixture, commented, unserved_item},
        ready_marks::Unmarked,
    },
    wait::changes::queue_update,
};

/// A workspace that watches the PR `pr`, whose unlinks forget its ready
/// marks.
async fn watching(pr: &str) -> (Fixture, SpaceId) {
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        tree: Box::new(crate::stand_in::tree::Apart),
        ..StandInRecords::default()
    };
    let mut fixture = Fixture::over("", records).await;
    let id = fixture.workspace("workspace", "fix").await.id;
    fixture.watch(&id, pr).await;
    (fixture, id)
}

#[tokio::test]
async fn linked_filters_preserve_other_cursors_and_unlink_drops_inflight_activity() {
    let (pr, issue) = (unserved_item("pulls/1"), unserved_item("issues/9"));
    let (fixture, id) = watching(&pr).await;
    let linked = (id.clone(), issue.clone());
    let link = move |tx: &shoal_store::Write<'_>| {
        crate::issue::details::link(tx, &linked.0, &linked.1);
        Ok(())
    };
    fixture.store.write(link).await.unwrap();
    let all = Selection::default();
    let observed = vec![
        (pr.clone(), commented("review")),
        (issue.clone(), commented("comment")),
    ];
    let updates = fixture.record_activity(&id, observed, &all).await.unwrap();
    assert_eq!(updates.len(), 2);
    let pending = async |url: &str| {
        fixture
            .links
            .pending_activity(&id, &[url.into()])
            .await
            .unwrap()
    };
    let pr_pending = pending(&pr).await;
    assert_eq!(pr_pending.len(), 1);
    fixture.acknowledge(&id, &pr_pending).await;
    let selector = SpaceSelector::id(&id);
    let cleared = fixture
        .links
        .set_pr(&fixture.daemon, &selector, Action::Clear);
    cleared.await.unwrap();
    assert_eq!(pending(&issue).await.len(), 1);
    let later = fixture.record_activity(&id, vec![(pr, commented("later"))], &all);
    assert!(later.await.unwrap().is_empty());
    let cleared = fixture.links.clear_issue(&fixture.daemon, &selector, None);
    cleared.await.unwrap();
    assert!(pending(&issue).await.is_empty());
    let later = fixture.record_activity(&id, vec![(issue, commented("later"))], &all);
    assert!(later.await.unwrap().is_empty());
    let explicit = Selection {
        kind: Some(LinkKind::Issue),
        input: Some("2".parse().unwrap()),
    };
    let observed = vec![("explicit".into(), commented("new"))];
    let updates = fixture
        .record_activity(&id, observed, &explicit)
        .await
        .unwrap();
    assert_eq!(updates.len(), 1);
    assert!(
        fixture
            .links
            .issue_registrations(&id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(fixture.links.pr_registration(&id).unwrap().is_none());
}

#[tokio::test]
async fn acknowledgement_keeps_queued_updates_and_those_a_newer_wait_needs() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let observed = vec![(pr.clone(), commented("review"))];
    let delivered = fixture.record_pr_activity(&id, observed).await.unwrap();
    let queued = Update {
        url: pr,
        kind: UpdateKind::BaseMerged,
        message: "base merged".into(),
        delivery: "queued".into(),
        check: None,
        workspace: None,
    };
    let (queuing, update) = (id.clone(), queued.clone());
    let queue = move |tx: &shoal_store::Write<'_>| queue_update(tx, &queuing, update).map(drop);
    fixture.store.write(queue).await.unwrap();
    let newer = fixture.links.waits().start(&id);
    fixture.acknowledge(&id, &delivered[..1]).await;
    let pending = fixture.pending_pr_activity(&id).await.unwrap();
    assert_eq!(pending, [delivered[0].clone(), queued.clone()]);
    drop(newer);
    fixture.acknowledge(&id, &delivered[..1]).await;
    assert_eq!(fixture.pending_pr_activity(&id).await.unwrap(), [queued]);
}

#[tokio::test]
async fn cursors_survive_restart_are_workspace_owned_and_clear_on_unwatch() {
    let pr = unserved_item("pulls/1");
    let (mut fixture, id) = watching(&pr).await;
    let other = fixture.workspace("other", "other").await.id;
    fixture.watch(&other, &pr).await;
    let changes = || vec![(pr.clone(), commented("first review"))];
    let first = fixture.record_pr_activity(&id, changes()).await.unwrap();
    assert_eq!(first.len(), 1);
    let replay = fixture.record_pr_activity(&id, changes()).await.unwrap();
    assert_eq!(replay, first);
    let others = fixture.record_pr_activity(&other, changes()).await.unwrap();
    assert_eq!(others.len(), 1);
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        tree: Box::new(crate::stand_in::tree::Apart),
        ..StandInRecords::default()
    };
    fixture.restart(records).await;
    assert_eq!(fixture.pending_pr_activity(&id).await.unwrap(), first);
    let selector = SpaceSelector::id(&id);
    let stale = vec!["stale-delivery".into()];
    let acknowledged = (fixture.links).acknowledge_pr_updates(&fixture.daemon, &selector, stale);
    acknowledged.await.unwrap();
    assert_eq!(fixture.pending_pr_activity(&id).await.unwrap(), first);
    fixture.acknowledge(&id, &first).await;
    assert!(
        fixture
            .record_pr_activity(&id, changes())
            .await
            .unwrap()
            .is_empty()
    );
    let edited = vec![(pr.clone(), commented("edited review"))];
    assert_eq!(
        fixture.record_pr_activity(&id, edited).await.unwrap().len(),
        1
    );
    let clear = || {
        fixture
            .links
            .set_pr(&fixture.daemon, &selector, Action::Clear)
    };
    clear().await.unwrap();
    let state = fixture.store.state();
    let recorded = state.dump().unwrap();
    let cursors = (recorded.iter())
        .filter(|(kind, _, cursor)| *kind == "pr_activity" && cursor["space_id"] == id.as_str());
    assert_eq!(cursors.count(), 0);
    assert!(fixture.record_pr_activity(&id, changes()).await.is_err());
    fixture.watch(&id, &unserved_item("pulls/6")).await;
    assert!(
        fixture
            .record_pr_activity(&id, changes())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(fixture.pending_pr_activity(&id).await.unwrap().is_empty());
    clear().await.unwrap();
    let prs = Selection {
        kind: Some(LinkKind::Pr),
        input: None,
    };
    let wait = |seconds| {
        fixture
            .links
            .wait_items(&fixture.daemon, &selector, &prs, None, Some(seconds))
    };
    assert!(wait(0).await.is_err());
    assert!(wait(3601).await.is_err());
    // The longest timeout passes validation and reaches the missing links.
    let error = wait(3600).await.unwrap_err().to_string();
    assert!(error.contains("no linked items"), "{error}");
}
