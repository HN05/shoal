use serde_json::json;

use super::*;

#[test]
fn forgejo_statuses_need_every_status_and_known_states() {
    let combined = json!({"total_count": 5, "statuses": [
        {"context": "ci / rust", "status": "success"},
        {"context": "review", "status": "pending", "description": "Has started running"},
        {"context": "ci / docs", "status": "pending", "description": "Waiting to run"},
        {"context": "ci / musl", "status": "failure", "description": "Has been cancelled"},
        {"context": "ci / crates", "status": "failure", "description": "Failing after 2m"}
    ]});
    assert_eq!(
        statuses(&combined).unwrap(),
        [
            HeadCheck {
                name: "ci / rust".into(),
                state: CheckState::Success,
                description: None
            },
            HeadCheck {
                name: "review".into(),
                state: CheckState::Pending,
                description: Some("Has started running".into())
            },
            HeadCheck {
                name: "ci / docs".into(),
                state: CheckState::Waiting,
                description: Some("Waiting to run".into())
            },
            HeadCheck {
                name: "ci / musl".into(),
                state: CheckState::Cancelled,
                description: Some("Has been cancelled".into())
            },
            HeadCheck {
                name: "ci / crates".into(),
                state: CheckState::Failure,
                description: Some("Failing after 2m".into())
            },
        ]
    );
    assert!(
        statuses(&json!({"total_count": 0, "statuses": null}))
            .unwrap()
            .is_empty()
    );
    let partial = json!({"total_count": 4, "statuses": combined["statuses"]});
    assert!(statuses(&partial).is_err());
    let unknown = json!({"total_count": 1, "statuses": [{"context": "x", "status": "later"}]});
    assert!(statuses(&unknown).is_err());
}

#[test]
fn line_comments_join_the_thread_of_their_review_on_the_same_line() {
    let comment = |id: u64, line: u64| json!({"id": id, "path": "a.rs", "position": line, "body": "", "user": {"login": "ann"}});
    let reviews = [
        (
            json!({"id": 1}),
            json!([comment(10, 2), comment(12, 2), comment(13, 5)]),
        ),
        (json!({"id": 2}), json!([comment(11, 2)])),
    ];
    let parts: Vec<_> = (line_entries(&reviews).unwrap().into_iter())
        .map(|(key, entry)| (key, entry.part))
        .collect();
    assert_eq!(
        parts,
        [
            ("10".into(), Some(ReviewPart::line(10, 10))),
            ("12".into(), Some(ReviewPart::line(12, 10))),
            ("13".into(), Some(ReviewPart::line(13, 13))),
            ("11".into(), Some(ReviewPart::line(11, 11))),
        ]
    );
}
