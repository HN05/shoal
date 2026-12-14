use super::*;

#[test]
fn a_record_from_before_one_relation_per_item_records_each_item_once() {
    let item = |url: &str| LinkedItem {
        url: url.parse().unwrap(),
        title: None,
    };
    let (issue, run, other) = (
        "https://forge/o/r/issues/1",
        "https://forge/o/r/actions/runs/4",
        "https://forge/o/r/issues/5",
    );
    let links = SpaceLinks {
        issues: vec![item(issue)],
        prs: Vec::new(),
        opened: vec![item(issue), item(run)],
        related: vec![item(run), item(other)],
        subject: None,
        assignees: Vec::new(),
    };
    assert_eq!(
        super::recorded(&links),
        [
            (Relation::Opened, item(run)),
            (Relation::Related, item(other))
        ]
    );
}

#[tokio::test]
async fn restoring_a_plan_preserves_its_watch_and_planning_reservation() {
    use crate::stand_in::fixture::Fixture;
    let mut fixture = Fixture::new("").await;
    let original = fixture.chat("original", Some("repo"), "plan").await;
    let restored = fixture.chat("restored", Some("repo"), "plan").await;
    let issue: ItemRef = "https://forge.example/team/repo/issues/7".parse().unwrap();
    fixture
        .links
        .relate_subject(
            &fixture.daemon,
            &original.id,
            issue.clone(),
            None,
            Claim::Shared,
        )
        .await
        .unwrap();
    let carried = serde_json::to_vec(&fixture.space_links(&original.id)).unwrap();
    let links = serde_json::from_slice(&carried).unwrap();
    let warnings = fixture
        .links
        .relink_space(&fixture.daemon, &restored.id, &links, Caller::root())
        .await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let state = fixture.store.state();
    let followed = crate::wait::followed::followed_items(&state, &restored.id, None).unwrap();
    assert!(
        crate::issue::subjects::plans(&state)
            .any(|(id, url)| id == &restored.id && url == issue.url())
    );
    assert_eq!(followed, [issue]);
}
