use std::collections::BTreeSet;

use shoal_forge_types::numbers::CommentId;

use super::{ReviewPart, ReviewSync};
use crate::updates::{Entry, Snapshot};

const AGENT: &str = "shoal-bot";

fn sync(linked: &[u64]) -> ReviewSync {
    ReviewSync {
        agent: AGENT.into(),
        linked: linked.iter().copied().map(CommentId::new).collect(),
    }
}

fn entry(text: &str, author: &str, part: Option<ReviewPart>) -> Entry {
    Entry::new(text.into(), author.into()).of_review(part)
}

fn snapshot(entries: &[(&str, Entry)]) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for (key, entry) in entries {
        snapshot.comments.insert((*key).into(), entry.clone());
    }
    snapshot
}

/// The keys whose readings in `next` a change since `previous` reports,
/// once `sync` took those it delivers as seen.
fn reported(previous: &Snapshot, next: &Snapshot, sync: &ReviewSync) -> BTreeSet<String> {
    let mut seen = previous.clone();
    seen.adopt_synced(next, sync);
    (next.comments.iter())
        .filter(|(key, entry)| seen.comments.get(*key) != Some(*entry))
        .map(|(key, _)| key.clone())
        .collect()
}

#[test]
fn a_new_review_by_another_login_is_left_to_the_import() {
    let review = Some(ReviewPart::Review);
    let next = snapshot(&[
        ("reviews:1", entry("lgtm", "Ann", review)),
        ("reviews:2", entry("done", AGENT, review)),
        ("discussion:3", entry("hi", "ann", None)),
    ]);
    let reported = reported(&Snapshot::default(), &next, &sync(&[]));
    assert_eq!(
        reported,
        BTreeSet::from(["reviews:2".into(), "discussion:3".into()])
    );
}

#[test]
fn an_edited_review_and_a_verdict_are_reported() {
    let previous = snapshot(&[("reviews:1", entry("lgtm", "ann", Some(ReviewPart::Review)))]);
    let next = snapshot(&[
        ("reviews:1", entry("lgtm!", "ann", Some(ReviewPart::Review))),
        ("verdict:bob", entry("Approved", "bob", None)),
    ]);
    let reported = reported(&previous, &next, &sync(&[]));
    assert_eq!(
        reported,
        BTreeSet::from(["reviews:1".into(), "verdict:bob".into()])
    );
}

#[test]
fn replies_in_linked_threads_and_threads_others_open_are_left_to_the_sync() {
    let line = |comment, thread| Some(ReviewPart::line(comment, thread));
    let next = snapshot(&[
        ("inline:10", entry("finding", AGENT, line(10, 10))),
        ("inline:11", entry("why?", "ann", line(11, 10))),
        ("inline:12", entry("answer", AGENT, line(12, 10))),
        ("inline:20", entry("nit", "ann", line(20, 20))),
        ("inline:30", entry("own note", AGENT, line(30, 30))),
        ("inline:31", entry("agreed", "ann", line(31, 30))),
    ]);
    let reported = reported(&Snapshot::default(), &next, &sync(&[10]));
    assert_eq!(
        reported,
        BTreeSet::from(["inline:30".into(), "inline:31".into()])
    );
}

#[test]
fn an_edited_reply_in_a_linked_thread_is_reported() {
    let part = Some(ReviewPart::line(11, 10));
    let previous = snapshot(&[("inline:11", entry("why?", "ann", part))]);
    let next = snapshot(&[("inline:11", entry("why not?", "ann", part))]);
    let reported = reported(&previous, &next, &sync(&[10]));
    assert_eq!(reported, BTreeSet::from(["inline:11".into()]));
}
