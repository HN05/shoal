use super::*;
use crate::reviews::CommitPart;

fn review(commit: &str, series: Option<&str>) -> Review {
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0, "head": commit,
    }))
    .unwrap();
    review.part = series.map(|series| CommitPart {
        series: series.into(),
        base: "b0".into(),
        lead: ReviewId(4),
        position: 1,
        count: 2,
        subject: "One".to_owned(),
        patch_id: "p1".to_owned(),
    });
    review
}

#[test]
fn a_review_is_outdated_once_head_moves_past_what_its_request_asked_for() {
    let head = CommitId::from("b");
    assert!(!is_outdated(&review("b", None), &head));
    assert!(is_outdated(&review("a", None), &head));
    assert!(!is_outdated(&review("a", Some("b")), &head));
    assert!(is_outdated(&review("a", Some("a")), &head));
}

#[tokio::test]
async fn a_review_is_found_by_its_number_once_its_workspace_becomes_a_chat() {
    let fixture = crate::stand_in::Fixture::new(tempfile::tempdir().unwrap(), "").await;
    let workspace = fixture.workspace.id.clone();
    let started = (fixture.reviews.store).write(move |tx| {
        crate::written::store::joined(tx, &workspace, &crate::written::Writer::User, true)
    });
    let id = started.await.unwrap().unwrap();
    (fixture.recorded.in_chat).store(true, std::sync::atomic::Ordering::Relaxed);
    let chat = fixture.selector();
    let found = (fixture.reviews).by_number(&*fixture.daemon, &chat, 1);
    assert_eq!(found.await.unwrap(), id);
}

#[test]
fn a_chat_publishes_reviews_of_the_prs_it_links_newest_first() {
    let linked = "https://forge.example/team/repo/pulls/7";
    let of_pr = |id: i64, url: &str| {
        let mut review = review("b", None);
        review.id = ReviewId(id);
        review.target = serde_json::from_value(serde_json::json!({
            "kind": "pr", "url": url, "head": "topic", "base": "main", "publish": false,
        }))
        .unwrap();
        review
    };
    let reviews = vec![
        review("b", None),
        of_pr(3, "https://forge.example/team/repo/pulls/8"),
        of_pr(2, linked),
        of_pr(1, linked),
    ];
    let links = SpaceLinks {
        prs: vec![crate::model::LinkedItem {
            url: linked.parse().unwrap(),
            title: None,
        }],
        ..SpaceLinks::default()
    };
    let ids: Vec<ReviewId> = of_linked_prs(reviews, &links)
        .map(|review| review.id)
        .collect();
    assert_eq!(ids, [ReviewId(2), ReviewId(1)]);
}

#[tokio::test]
async fn a_scoped_caller_in_a_chat_lists_the_reviews_of_its_linked_prs_that_it_reads() {
    let fixture = crate::stand_in::reviewed::reviewed_fixture().await;
    let (id, _) = fixture.reviewed(false, "one\n").await;
    let chat = fixture.chat_linking(crate::stand_in::reviewed::PULL);
    let caller = Caller::of_space("chat".into());
    let listed = || async {
        let listed = (fixture.reviews).listed(&*fixture.daemon, &caller, Some(&chat), None);
        let ids: Vec<ReviewId> = listed
            .await
            .unwrap()
            .iter()
            .map(|review| review.id)
            .collect();
        ids
    };
    assert_eq!(listed().await, []);
    fixture
        .recorded
        .reached
        .lock()
        .unwrap()
        .push(Question::Read);
    assert_eq!(listed().await, [id]);
}
