use super::*;

#[test]
fn review_ids_are_positive_integers() {
    assert_eq!("17".parse::<ReviewId>().unwrap(), ReviewId(17));
    assert_eq!(serde_json::to_string(&ReviewId(17)).unwrap(), "17");
    assert_eq!(
        serde_json::from_str::<ReviewId>("17").unwrap(),
        ReviewId(17)
    );
    for text in ["0", "-1", "a", "17.2"] {
        assert!(text.parse::<ReviewId>().is_err(), "{text}");
    }
}

fn thread(item: u32, severity: &str) -> Thread {
    serde_json::from_value(serde_json::json!({
        "id": item, "space_number": 2, "item": item, "space_id": "w1", "space": "cache",
        "kind": "review", "finding": {"severity": severity, "review": 1},
        "name": "Unchecked index", "opener": "shoal",
        "holder": {"kind": "space", "id": "w1"}, "created_at": 0,
    }))
    .unwrap()
}

#[test]
fn status_counts_findings_by_severity() {
    let threads = [
        thread(1, "should-fix"),
        thread(2, "blocker"),
        thread(3, "should-fix"),
    ];
    assert_eq!(severity_counts(&threads), "1 blocker, 2 should-fix");
    assert_eq!(severity_counts(&[]), "");
}

#[test]
fn a_finished_review_counts_the_findings_it_reopened() {
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "w1", "workspace": "cache", "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "r1"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap();
    assert_eq!(review.status(), "finished: no findings");
    review.reopened.push(thread(1, "nit"));
    assert_eq!(review.status(), "finished: 1 reopened");
    review.threads.push(thread(2, "blocker"));
    assert_eq!(review.status(), "finished: 1 blocker, 1 reopened");
}

#[test]
fn a_reviewers_pending_review_is_reviewing_and_a_writers_pending() {
    let review = |author: serde_json::Value| -> Review {
        serde_json::from_value(serde_json::json!({
            "id": 4, "number": 1, "workspace_id": "w1", "workspace": "cache", "target": {"kind": "workspace"},
            "author": author, "state": "pending", "created_at": 0,
        }))
        .unwrap()
    };
    let by_reviewer = review(serde_json::json!({
        "by": "reviewer", "space": {"id": "r1"}, "agent": "claude",
    }));
    assert_eq!(by_reviewer.status(), "reviewing");
    let mut by_user = review(serde_json::json!({"by": "user"}));
    assert_eq!(by_user.status(), "pending");
    by_user.threads.push(thread(1, "nit"));
    assert_eq!(by_user.status(), "pending: 1 nit");
}

#[test]
fn influences_read_as_one_line_naming_who_made_each() {
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "w1", "workspace": "cache", "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "r1"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap();
    assert_eq!(review.influenced(), None);
    let by = ThreadSpace {
        id: "w1".into(),
        name: Some("cache".into()),
        number: Some(3.into()),
    };
    for (kind, vouched) in [
        (InfluenceKind::Message, true),
        (InfluenceKind::Permissions, false),
    ] {
        let at = crate::time::UnixTime::from_seconds(1);
        let by = by.clone();
        review.influences.push(Influence {
            kind,
            by,
            at,
            vouched,
        });
    }
    let line = review.influenced().unwrap();
    let expected = format!("message by {0} (vouched), permissions by {0}", by.label());
    assert_eq!(line, expected);
}

#[test]
fn a_review_is_steered_while_an_influence_lacks_the_users_vouch() {
    let influence = |vouched| Influence {
        kind: InfluenceKind::Message,
        by: ThreadSpace::here("w1".into()),
        at: crate::time::UnixTime::from_seconds(1),
        vouched,
    };
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "w1", "workspace": "cache", "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "r1"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
    }))
    .unwrap();
    assert!(!review.steered());
    review.influences.push(influence(true));
    assert!(!review.steered());
    review.influences.push(influence(false));
    assert!(review.steered());
}
