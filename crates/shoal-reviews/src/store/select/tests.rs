use proptest::{collection::vec, option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::store::records::StoredReview;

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

/// A workspace's review as a generator gives it: its ID, its subject, 0
/// for the workspace or a PR's number, whether it recorded a session, and
/// the commit it is of, if any.
type Given = (i64, u32, bool, Option<u32>);

/// A workspace's reviews, in any order.
fn workspace_reviews() -> impl Strategy<Value = Vec<Given>> {
    vec((0..3u32, any::<bool>(), option::of(0..3u32)), 0..12)
        .prop_map(|reviews| {
            (reviews.into_iter().zip(1..))
                .map(|((subject, recorded, head), id)| (id, subject, recorded, head))
                .collect::<Vec<_>>()
        })
        .prop_shuffle()
}

fn commit(head: u32) -> CommitId {
    CommitId::from(format!("commit-{head}"))
}

fn given_row(&(id, subject, recorded, head): &Given) -> Row {
    let target = match subject {
        0 => ReviewTarget::Workspace,
        number => pr(number),
    };
    let session = recorded.then(|| format!("session-{id}"));
    let head = head.map(commit);
    Row {
        id: ReviewId(id),
        target,
        record: record(session.as_deref(), head.as_ref().map(CommitId::as_str)),
    }
}

proptest! {
    #![proptest_config(config())]

    /// The session found is the one the latest review of the asked review's
    /// subject recorded, among those asked for, whatever the rows' order.
    #[test]
    fn the_session_found_is_the_latest_of_the_subject(
        reviews in workspace_reviews(),
        asked in 1..13i64,
        earlier in any::<bool>(),
    ) {
        let which = if earlier { Reviews::Earlier } else { Reviews::All };
        let subject = (reviews.iter()).find(|given| given.0 == asked).map(|given| given.1);
        let latest = (reviews.iter())
            .filter(|&&(id, of, recorded, _)| {
                Some(of) == subject && recorded && (which == Reviews::All || id < asked)
            })
            .map(|given| ReviewId(given.0))
            .max();
        let rows = reviews.iter().map(given_row).collect();
        let found = latest_session(rows, ReviewId(asked), which);
        prop_assert_eq!(found.map(|(id, _, _)| id), latest);
    }

    /// The reviews at a commit are those of that commit, in the order the
    /// rows list them.
    #[test]
    fn the_reviews_at_a_commit_are_its_own_in_order(
        reviews in workspace_reviews(),
        head in 0..3u32,
    ) {
        let expected: Vec<_> = (reviews.iter())
            .filter(|given| given.3 == Some(head))
            .map(|given| ReviewId(given.0))
            .collect();
        let rows = (reviews.iter())
            .map(given_row)
            .map(|row| (row.id, row.record))
            .collect();
        prop_assert_eq!(at_head(rows, &commit(head)), expected);
    }
}
