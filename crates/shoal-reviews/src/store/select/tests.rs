use super::*;
use crate::store::records::StoredReview;
use shoal_protocol::time::UnixTime;

fn pr(number: u32) -> ReviewTarget {
    ReviewTarget::Pr {
        url: format!("https://forge.example/team/repo/pulls/{number}")
            .parse()
            .unwrap(),
        head: "topic".into(),
        base: "main".into(),
        post: false,
    }
}

fn record(session: Option<&str>, head: Option<&str>) -> StoredReview {
    StoredReview {
        reviewer: session.map(|_| Agent::unchecked("claude".into())),
        session: session.map(|session| AgentSessionId::from(session.to_owned())),
        head: head.map(|head| head.parse().unwrap()),
        ..StoredReview::new(UnixTime::from_seconds(1))
    }
}

fn row(id: i64, target: ReviewTarget, session: Option<&str>) -> Row {
    Row {
        id: ReviewId(id),
        target,
        record: record(session, None),
    }
}

fn rows() -> Vec<Row> {
    vec![
        row(1, ReviewTarget::Workspace, Some("workspace-1")),
        row(2, pr(8), Some("pr-8-a")),
        row(3, pr(9), Some("pr-9")),
        row(4, pr(8), None),
        row(5, pr(8), Some("pr-8-b")),
        row(6, ReviewTarget::Workspace, None),
    ]
}

fn session(found: Option<(ReviewId, Agent, AgentSessionId)>) -> Option<(i64, String)> {
    found.map(|(id, _, session)| (id.0, session.as_str().to_owned()))
}

#[test]
fn a_review_continues_the_latest_earlier_session_of_its_own_subject() {
    let earlier = |id| session(latest_session(rows(), ReviewId(id), Reviews::Earlier));
    assert_eq!(earlier(4), Some((2, "pr-8-a".into())));
    assert_eq!(earlier(6), Some((1, "workspace-1".into())));
    assert_eq!(earlier(3), None);
    assert_eq!(earlier(2), None);
}

#[test]
fn the_latest_session_of_a_subject_counts_every_review_of_it() {
    let all = |id| session(latest_session(rows(), ReviewId(id), Reviews::All));
    assert_eq!(all(2), Some((5, "pr-8-b".into())));
    assert_eq!(all(3), Some((3, "pr-9".into())));
    assert_eq!(all(7), None);
}

#[test]
fn only_the_reviews_of_a_commit_are_at_it() {
    let head: CommitId = "a1b2c3d".parse().unwrap();
    let rows = vec![
        (ReviewId(1), record(None, Some("a1b2c3d"))),
        (ReviewId(2), record(None, Some("f0e1d2c"))),
        (ReviewId(3), record(None, None)),
        (ReviewId(4), record(None, Some("a1b2c3d"))),
    ];
    assert_eq!(at_head(rows, &head), [ReviewId(1), ReviewId(4)]);
}
