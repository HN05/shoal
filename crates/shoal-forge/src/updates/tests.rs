use super::*;
use crate::items::item::ItemSteps;
use serde_json::json;
use shoal_forge_types::{
    ForgeRepo,
    ci::job_failure::{FailedTests, JobEnding},
    items::{
        dependency::Dependency,
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
};

#[test]
fn activity_changes_report_finished_checks_without_waiting_for_the_set() {
    let mut pending = Snapshot::default();
    let check = |name: &str, complete: bool| Check {
        name: name.into(),
        state: match complete {
            true => CheckState::Success,
            false => CheckState::Pending,
        },
        revision: "1".into(),
        description: None,
    };
    pending.checks.insert("rust".into(), check("rust", false));
    pending
        .checks
        .insert("review".into(), check("review", false));
    pending.conflict = Some(true);
    assert!(Snapshot::default().changes(&pending, "pr").is_empty());
    let mut reviewed = pending.clone();
    reviewed
        .checks
        .insert("review".into(), check("review", true));
    reviewed.comments.insert("review".into(), "finding".into());
    reviewed.normalize(&pending, UnixTime::from_seconds(1000));
    let updates = pending.changes(&reviewed, "pr");
    assert_eq!(
        updates.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [
            UpdateKind::Comment,
            UpdateKind::CiCompleted,
            UpdateKind::MergeConflict
        ]
    );
    assert_eq!(updates[1].message, "review: success");
    assert!(reviewed.changes(&reviewed, "pr").is_empty());
    let mut closed = reviewed.clone();
    closed.kind = Some(SnapshotKind::Pr);
    closed.state = Some(SnapshotState::Closed);
    assert_eq!(reviewed.changes(&closed, "pr")[0].kind, UpdateKind::Closed);
}

#[test]
fn a_finished_check_reposted_with_a_new_description_reports_no_new_result() {
    let check = |description: &str| Check {
        name: "shoal/review".into(),
        state: CheckState::Failure,
        revision: "1".into(),
        description: Some(description.into()),
    };
    let mut seen = Snapshot::default();
    let failed = check("2/2 commits reviewed, 2 findings open: s3/t1, s3/t2");
    seen.checks.insert("shoal/review".into(), failed);
    let mut next = seen.clone();
    let reposted = check("2/2 commits reviewed, 1 finding open: s3/t2");
    next.checks.insert("shoal/review".into(), reposted);
    next.normalize(&seen, UnixTime::from_seconds(1000));
    let updates = seen.changes(&next, "pr");
    assert!(updates.is_empty(), "{updates:?}");
}

#[test]
fn conflicts_are_reported_again_for_a_new_head_or_base_once_confirmed() {
    let poll = |previous: &Snapshot, head: &str, base: &str, conflict| {
        let mut next = Snapshot {
            conflict,
            conflict_at: MergeRevision {
                head: Some(head.into()),
                base: Some(base.into()),
            },
            ..Default::default()
        };
        next.normalize(previous, UnixTime::from_seconds(1000));
        let messages = previous
            .changes(&next, "pr")
            .into_iter()
            .map(|update| update.message)
            .collect::<Vec<_>>();
        (next, messages)
    };
    let (seen, messages) = poll(&Snapshot::default(), "a", "m1", Some(true));
    assert!(messages.is_empty());
    let (first, messages) = poll(&seen, "a", "m1", Some(true));
    assert_eq!(messages.len(), 1);
    // Right after a push the forge may still show the old head's result.
    let (pushed, messages) = poll(&first, "b", "m1", Some(true));
    assert!(messages.is_empty());
    let (confirmed, messages) = poll(&pushed, "b", "m1", Some(true));
    assert!(messages[0].contains("after the push"), "{messages:?}");
    let (persisting, messages) = poll(&confirmed, "b", "m1", Some(true));
    assert!(messages.is_empty());
    let (moved, messages) = poll(&persisting, "b", "m2", Some(true));
    assert!(messages.is_empty());
    let (unknown, messages) = poll(&moved, "", "", None);
    assert!(messages.is_empty());
    let (_, messages) = poll(&unknown, "b", "m2", Some(true));
    assert!(messages[0].contains("base branch"), "{messages:?}");
    let (mergeable, messages) = poll(&moved, "c", "m2", Some(false));
    assert!(messages.is_empty());
    let (conflicting, messages) = poll(&mergeable, "c", "m3", Some(true));
    assert!(messages.is_empty());
    let (_, messages) = poll(&conflicting, "c", "m3", Some(true));
    assert_eq!(messages.len(), 1);
}

#[test]
fn a_sources_failures_are_reported_once_per_outage() {
    let start = UnixTime::from_seconds(1000);
    let second = Duration::from_secs(1);
    let poll = |previous: &Snapshot, error: Option<&str>, now| {
        let mut next = Snapshot::default();
        if let Some(error) = error {
            next.errors.insert("CI".into(), error.into());
        }
        next.normalize(previous, now);
        let kinds = previous
            .changes(&next, "pr")
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>();
        (next, kinds)
    };
    let (first, kinds) = poll(&Snapshot::default(), Some("did not finish"), start);
    assert_eq!(kinds, [UpdateKind::LookupFailed]);
    let (changed, kinds) = poll(&first, Some("could not resolve host"), start + second);
    assert!(kinds.is_empty());
    let (passed, kinds) = poll(&changed, None, start + second * 2);
    assert!(kinds.is_empty());
    let mut outage = passed;
    let errors = ["could not resolve host", "did not finish"];
    for half_intervals in 1..=6 {
        let now = start + FAILURE_REPORT_INTERVAL / 2 * half_intervals;
        let error = errors[half_intervals as usize % 2];
        let (next, kinds) = poll(&outage, Some(error), now);
        assert!(
            kinds.is_empty(),
            "{kinds:?} after {half_intervals} half intervals"
        );
        outage = next;
    }
    let last_failure = start + FAILURE_REPORT_INTERVAL * 3;
    let (quiet, kinds) = poll(
        &outage,
        None,
        last_failure + FAILURE_REPORT_INTERVAL - second,
    );
    assert!(kinds.is_empty());
    assert!(!quiet.reported.is_empty());
    let (recovered, kinds) = poll(&quiet, None, last_failure + FAILURE_REPORT_INTERVAL);
    assert!(kinds.is_empty());
    assert!(recovered.reported.is_empty());
    let (_, kinds) = poll(
        &recovered,
        Some("did not finish"),
        last_failure + FAILURE_REPORT_INTERVAL * 2,
    );
    assert_eq!(kinds, [UpdateKind::LookupFailed]);
    let (_, kinds) = poll(
        &outage,
        Some("did not finish"),
        last_failure + FAILURE_REPORT_INTERVAL,
    );
    assert_eq!(kinds, [UpdateKind::LookupFailed]);
}

#[test]
fn an_unread_item_keeps_its_activity_and_reports_its_failure_once() {
    let mut seen = Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Open));
    seen.comments.insert("discussion:1".into(), "hello".into());
    let poll = |previous: &Snapshot, now| {
        let refused = anyhow::anyhow!("connection refused");
        let mut next = Snapshot::unread_item(LinkKind::Issue, &refused);
        next.normalize(previous, UnixTime::from_seconds(now));
        let updates = previous.changes(&next, "issue");
        (next, updates)
    };
    let (unread, updates) = poll(&seen, 1000);
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::LookupFailed);
    assert_eq!(
        updates[0].message,
        "issue lookup failed: connection refused"
    );
    assert_eq!(unread.state, Some(SnapshotState::Open));
    assert_eq!(unread.comments, seen.comments);
    let (still, updates) = poll(&unread, 1001);
    assert!(updates.is_empty(), "{updates:?}");
    let mut read = seen.clone();
    read.normalize(&still, UnixTime::from_seconds(1002));
    assert!(still.changes(&read, "issue").is_empty());
}

#[test]
fn deleting_one_of_several_comments_is_reported() {
    let mut both = Snapshot::default();
    both.record_comments(
        DISCUSSION,
        Ok(vec![("1".into(), "hi".into()), ("2".into(), "typo".into())]),
    );
    let mut one = Snapshot::default();
    one.record_comments(DISCUSSION, Ok(vec![("1".into(), "hi".into())]));
    assert_eq!(both.changes(&one, "pr")[0].kind, UpdateKind::Comment);
    assert!(one.changes(&one, "pr").is_empty());
}

#[test]
fn a_new_comment_with_a_notice_is_reported_by_it_alone() {
    let read = |text: &str, author: &str| {
        Entry::new(text.into(), author.into()).with_body(Some(text.into()))
    };
    let previous = Snapshot::default();
    let mut next = Snapshot::default();
    next.record_comments(
        DISCUSSION,
        Ok(vec![
            ("1".into(), read("Removed: the check failed", "queue")),
            ("2".into(), read("thanks", "alice")),
        ]),
    );
    let texts: Vec<_> = next.comment_texts().collect();
    assert_eq!(
        texts,
        [("queue", "Removed: the check failed"), ("alice", "thanks")]
    );

    next.tell_comments(|author, text| (author == "queue").then(|| format!("Queue: {text}")));
    let updates = previous.changes(&next, "pr");

    let messages: Vec<_> = (updates.iter())
        .map(|update| update.message.as_str())
        .collect();
    assert!(
        messages.len() == 2
            && messages[0].starts_with("1 new comment from alice;")
            && messages[1] == "Queue: Removed: the check failed",
        "{messages:?}"
    );
    assert!(
        updates
            .iter()
            .all(|update| update.kind == UpdateKind::Comment)
    );
}

#[test]
fn a_notice_is_told_once_and_survives_the_store() {
    let mut first = Snapshot::default();
    let comment = Entry::new("Removed".into(), "queue".into()).with_body(Some("Removed".into()));
    first.record_comments(DISCUSSION, Ok(vec![("1".into(), comment)]));
    first.tell_comments(|_, text| Some(text.to_owned()));
    let stored: Snapshot = serde_json::from_value(serde_json::to_value(&first).unwrap()).unwrap();

    assert_eq!(
        Snapshot::default().changes(&stored, "pr")[0].message,
        "Removed"
    );
    assert!(stored.changes(&stored, "pr").is_empty());
    assert_eq!(stored.comment_texts().count(), 0);
}

#[test]
fn a_kept_snapshot_holds_no_comment_text() {
    let mut read = Snapshot::default();
    let comment = Entry::new("Removed".into(), "queue".into()).with_body(Some("Removed".into()));
    read.record_comments(DISCUSSION, Ok(vec![("1".into(), comment)]));
    assert_eq!(read.comment_texts().count(), 1);
    assert_eq!(read.kept().comment_texts().count(), 0);
}

#[test]
fn comment_updates_count_changes_by_kind_and_author() {
    let entry = |text: &str, author: &str| Entry::new(text.into(), author.into());
    let mut previous = Snapshot::default();
    previous.record_comments(
        DISCUSSION,
        Ok(vec![
            ("1".into(), entry("typo", "alice")),
            ("2".into(), entry("old", "bob")),
        ]),
    );
    previous.record_comments("reviews", Ok(vec![("3".into(), entry("finding", "bot"))]));
    let mut next = Snapshot::default();
    next.record_comments(
        DISCUSSION,
        Ok(vec![
            ("1".into(), entry("fixed", "alice")),
            ("4".into(), entry("rebase", "alice")),
            ("5".into(), entry("and docs", "alice")),
        ]),
    );
    next.record_comments(
        "reviews",
        Ok(vec![
            ("3".into(), entry("finding", "bot")),
            ("6".into(), entry("blocker", "bot")),
        ]),
    );
    next.comments.insert("inline:7".into(), entry("nit", "bot"));
    let updates = previous.changes(&next, "pr");
    assert_eq!(updates.len(), 1);
    assert!(
        updates[0].message.starts_with(
            "2 new comments from alice, 1 new inline comment from bot, 1 new review from bot, \
             1 edited comment from alice, 1 deleted comment from bob;"
        ),
        "{}",
        updates[0].message
    );
    let mut answered = next.clone();
    answered
        .comments
        .insert("reviews:6".into(), entry("blocker, 1 reply", "bot"));
    let message = &next.changes(&answered, "pr")[0].message;
    assert!(
        message.starts_with("1 updated review from bot;"),
        "{message}"
    );
}

#[test]
fn a_snapshot_without_a_kind_reports_the_next_observations_state() {
    let saved = |state: SnapshotState| -> Snapshot {
        let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
        serde_json::from_value::<Snapshot>(record)
            .unwrap()
            .with_state(Some(state))
    };
    let closed = Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Closed));
    let updates = saved(SnapshotState::Open).changes(&closed, "issue");
    assert_eq!(updates[0].kind, UpdateKind::Closed);
    assert!(updates[0].message.starts_with("Issue"));
    let record = serde_json::to_value(&closed).unwrap();
    let stored = serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(closed.state());
    assert!(stored.changes(&closed, "issue").is_empty());
    assert_eq!(stored.kind, Some(SnapshotKind::Issue));
}

#[test]
fn a_stored_snapshot_keeps_its_state_apart_from_its_record() {
    let merged = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Merged));
    let record = serde_json::to_value(&merged).unwrap();
    assert!(record.get("state").is_none());
    let stored = serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(merged.state());
    assert_eq!(
        (stored.kind, stored.state()),
        (Some(SnapshotKind::Pr), Some(SnapshotState::Merged))
    );
}

#[test]
fn commits_a_snapshot_lacks_are_stored_as_empty_text() {
    let issue = Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Open));
    let stored = serde_json::to_value(&issue).unwrap();
    assert!(stored.get("head").is_none() && stored.get("base").is_none());
    assert_eq!(stored["conflict_at"], json!({"head": "", "base": ""}));
    let read: Snapshot = serde_json::from_value(stored).unwrap();
    assert_eq!(
        (read.head, read.conflict_at),
        (None, MergeRevision::default())
    );
    let pr = Snapshot {
        head: Some("1".into()),
        conflict_at: MergeRevision {
            head: Some("1".into()),
            base: None,
        },
        ..Snapshot::default()
    };
    let stored = serde_json::to_value(&pr).unwrap();
    assert_eq!(stored["head"], "1");
    assert_eq!(stored["conflict_at"], json!({"head": "1", "base": ""}));
}

#[test]
fn checks_saved_in_forge_casings_match_the_same_checks() {
    let record = json!({
        "comments": {}, "conflict": null, "errors": {}, "head": "1",
        "checks": {
            "rust": {"name": "rust", "state": "SUCCESS", "revision": "1", "complete": true},
            "lint": {"name": "lint", "state": "Pending", "revision": "1", "complete": false},
            "deploy": {"name": "deploy", "state": "EXPECTED", "revision": "1", "complete": false},
        },
    });
    let saved = serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(SnapshotState::Open));
    assert!(saved.checks_pending());
    let mut next = saved.clone();
    for (name, state) in [
        ("rust", CheckState::Success),
        ("lint", CheckState::Pending),
        ("deploy", CheckState::Expected),
    ] {
        let check = Check {
            name: name.into(),
            state,
            revision: "1".into(),
            description: None,
        };
        next.checks.insert(name.into(), check);
    }
    assert!(saved.changes(&next, "pr").is_empty());
}

#[test]
fn reviewers_who_share_a_name_change_their_verdicts_one_at_a_time() {
    let verdicts = |pairs: &[(&str, &str)]| {
        let mut snapshot = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Open));
        let pairs = pairs
            .iter()
            .map(|(reviewer, verdict)| ((*reviewer).to_owned(), (*verdict).to_owned()));
        snapshot.record_comments("reviews", Ok(verdict_entries(pairs)));
        snapshot
    };
    let both = verdicts(&[
        ("alice", "ChangesRequested"),
        ("bob", "Approved"),
        ("bob", "Approved"),
    ]);
    let withdrawn = verdicts(&[("alice", "ChangesRequested"), ("bob", "Approved")]);
    let message = &both.changes(&withdrawn, "pr")[0].message;
    assert!(
        message.starts_with("1 updated review from bob;"),
        "{message}"
    );
}

#[test]
fn a_rate_limited_lookup_leaves_the_snapshot_incomplete_without_failing() {
    let limit = RateLimited {
        host: "forge.example".into(),
        limit: None,
        until: UnixTime::from_seconds(1),
    };
    let mut snapshot = Snapshot::default();
    let error = anyhow::Error::new(limit.clone()).context("GET comments");
    snapshot.record_comments(DISCUSSION, Err(error));
    snapshot.record_comments("reviews", Err(anyhow::anyhow!("HTTP 500")));
    assert_eq!(snapshot.errors.keys().collect::<Vec<_>>(), ["reviews"]);
    let error = snapshot.complete().unwrap_err();
    assert_eq!(rate_limited(&error), Some(&limit));
    assert!(Snapshot::default().complete().is_ok());
}

#[test]
fn a_failed_comment_lookup_keeps_that_sources_comments() {
    let mut previous = Snapshot::default();
    previous.record_comments("discussion", Ok(vec![("1".into(), "hi".into())]));
    previous.record_comments("reviews", Ok(vec![("2".into(), "lgtm".into())]));
    previous.record_comments("inline", Ok(vec![("3".into(), "nit".into())]));
    let mut failed = Snapshot::default();
    failed.record_comments("discussion", Err(anyhow::anyhow!("timed out")));
    failed.record_comments("reviews", Ok(Vec::new()));
    failed.record_comments("inline", Err(anyhow::anyhow!("HTTP 500")));
    failed.normalize(&previous, UnixTime::from_seconds(1000));
    assert_eq!(
        failed.comments.keys().collect::<Vec<_>>(),
        ["discussion:1", "inline:3"]
    );
    let mut recovered = failed.clone();
    recovered.errors.clear();
    assert!(failed.changes(&recovered, "pr").is_empty());
}

#[test]
fn authored_comments_wake_only_once_they_change() {
    let mut previous = Snapshot::default();
    previous.record_comments(DISCUSSION, Ok(vec![("1".into(), "hi".into())]));
    let mut authored = BTreeSet::from(["discussion:2".to_owned(), "discussion:3".to_owned()]);
    let mut next = previous.clone();
    next.record_comments(DISCUSSION, Ok(vec![("2".into(), "mine".into())]));
    previous.adopt_authored(&next, &mut authored);
    assert!(previous.changes(&next, "pr").is_empty());
    assert_eq!(authored, BTreeSet::from(["discussion:3".to_owned()]));
    let mut edited = next.clone();
    edited.record_comments(DISCUSSION, Ok(vec![("2".into(), "edited".into())]));
    next.adopt_authored(&edited, &mut authored);
    assert_eq!(next.changes(&edited, "pr")[0].kind, UpdateKind::Comment);
    let mut others = next.clone();
    others.record_comments(DISCUSSION, Ok(vec![("4".into(), "theirs".into())]));
    next.adopt_authored(&others, &mut authored);
    assert_eq!(next.changes(&others, "pr")[0].kind, UpdateKind::Comment);
}

#[test]
fn an_authored_reply_to_an_existing_review_is_taken_once_it_changes() {
    let mut previous = Snapshot::default();
    previous.record_comments("reviews", Ok(vec![("7".into(), "1 comment".into())]));
    let mut authored = BTreeSet::from(["reviews:7".to_owned()]);
    previous.adopt_authored(&previous.clone(), &mut authored);
    assert_eq!(authored.len(), 1);
    let mut replied = Snapshot::default();
    replied.record_comments("reviews", Ok(vec![("7".into(), "2 comments".into())]));
    previous.adopt_authored(&replied, &mut authored);
    assert!(authored.is_empty());
    assert!(previous.changes(&replied, "pr").is_empty());
}

#[test]
fn adopted_states_do_not_wake_even_before_a_first_observation() {
    let open = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Open));
    let mut closed = Snapshot::of(SnapshotKind::Pr, Some(SnapshotState::Closed));
    let mut seen = open.clone();
    seen.adopt_state(Some(SnapshotState::Closed));
    assert!(seen.changes(&closed, "pr").is_empty());
    closed.record_comments(DISCUSSION, Ok(vec![("1".into(), "theirs".into())]));
    let mut unseen = Snapshot::default();
    unseen.adopt_state(Some(SnapshotState::Closed));
    let kinds: Vec<_> = unseen
        .changes(&closed, "pr")
        .iter()
        .map(|update| update.kind)
        .collect();
    assert_eq!(kinds, [UpdateKind::Comment]);
}

#[test]
fn issue_closure_and_reopening_have_item_messages() {
    let mut opened = Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Open));
    let closed = Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Closed));
    let updates = opened.changes(&closed, "issue");
    assert_eq!(updates[0].kind, UpdateKind::Closed);
    assert!(updates[0].message.starts_with("Issue"));
    assert_eq!(
        closed.changes(&opened, "issue")[0].kind,
        UpdateKind::Reopened
    );
    opened.state = None;
    assert!(
        opened
            .changes(
                &Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Open)),
                "issue"
            )
            .is_empty()
    );
}

fn rest_snapshot(head: &str, conflict: bool, checks: &[(&str, CheckState)]) -> Snapshot {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let pull = json!({"number": 7, "title": "Fix", "state": "open", "mergeable": !conflict,
            "head": {"ref": "topic", "sha": head}, "base": {"ref": "main"}});
    let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
    let checks = checks
        .iter()
        .map(|&(name, state)| HeadCheck {
            name: name.into(),
            state,
            description: None,
        })
        .collect();
    let mut snapshot = Snapshot::default();
    snapshot.record_checks(&pull, Ok(checks));
    snapshot
}

#[test]
fn rest_checks_are_distinct_and_wake_when_they_complete() {
    let mut snapshot = rest_snapshot(
        "rev-1",
        true,
        &[
            ("review/default", CheckState::Success),
            ("rust", CheckState::Pending),
            ("docs", CheckState::Waiting),
            ("deploy", CheckState::Skipped),
        ],
    );
    snapshot.normalize(
        &rest_snapshot("rev-1", true, &[]),
        UnixTime::from_seconds(1000),
    );
    let updates = Snapshot::default().changes(&snapshot, "pr");
    assert_eq!(
        updates.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [
            UpdateKind::CiCompleted,
            UpdateKind::CiCompleted,
            UpdateKind::MergeConflict
        ]
    );
    let next = rest_snapshot(
        "rev-1",
        true,
        &[
            ("review/default", CheckState::Success),
            ("rust", CheckState::Failure),
            ("deploy", CheckState::Skipped),
        ],
    );
    let updates = snapshot.changes(&next, "pr");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].message, "rust: failure");
    assert_eq!(
        updates[0].check.as_ref().unwrap().result,
        CheckState::Failure
    );
}

#[test]
fn rest_same_conclusion_on_a_new_head_wakes_again() {
    let first = rest_snapshot("revision-one", false, &[("rust", CheckState::Success)]);
    let second = rest_snapshot("revision-two", false, &[("rust", CheckState::Success)]);
    let updates = first.changes(&second, "pr");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].kind, UpdateKind::CiCompleted);
}

#[test]
fn failed_ci_lookup_preserves_checks_while_comments_and_conflicts_wake() {
    let before = rest_snapshot("rev-1", true, &[("review", CheckState::Success)]);
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let pull = json!({"number": 7, "title": "Fix", "state": "open", "mergeable": false,
            "head": {"ref": "topic", "sha": "rev-1"}, "base": {"ref": "main"}});
    let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
    let mut failed = Snapshot::default();
    failed.record_checks(&pull, Err(anyhow::anyhow!("no status available")));
    failed
        .comments
        .insert("discussion:1".into(), "new finding".into());
    failed.normalize(&before, UnixTime::from_seconds(1000));
    let updates = before.changes(&failed, "pr");
    assert_eq!(
        updates.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [
            UpdateKind::Comment,
            UpdateKind::MergeConflict,
            UpdateKind::LookupFailed
        ]
    );
    assert!(
        updates[2].message.contains("no status available"),
        "{}",
        updates[2].message
    );
    assert!(failed.changes(&failed, "pr").is_empty());
    let mut recovered = rest_snapshot("rev-1", true, &[("review", CheckState::Success)]);
    recovered
        .comments
        .insert("discussion:1".into(), "new finding".into());
    assert!(failed.changes(&recovered, "pr").is_empty());
    let mut unknown = Snapshot::default();
    unknown.normalize(&recovered, UnixTime::from_seconds(1000));
    assert_eq!(unknown.conflict, Some(true));
}

#[test]
fn a_forgejo_conflict_is_reported_again_after_its_base_moves() {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let observe = |previous: &Snapshot, head: &str, base: &str| {
        let pull = json!({"number": 7, "title": "Fix", "state": "open", "mergeable": false,
                "head": {"ref": "topic", "sha": head}, "base": {"ref": "main", "sha": base}});
        let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.record_checks(&pull, Ok(Vec::new()));
        snapshot.normalize(previous, UnixTime::from_seconds(1000));
        let kinds = previous
            .changes(&snapshot, "pr")
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>();
        (snapshot, kinds)
    };
    let (seen, _) = observe(&Snapshot::default(), "rebased", "main-1");
    let (before, kinds) = observe(&seen, "rebased", "main-1");
    assert_eq!(kinds, [UpdateKind::MergeConflict]);
    let (returned, kinds) = observe(&before, "rebased", "main-2");
    assert!(kinds.is_empty());
    let (_, kinds) = observe(&returned, "rebased", "main-2");
    assert_eq!(kinds, [UpdateKind::MergeConflict]);
}

#[test]
fn a_forgejo_push_waits_for_a_second_poll_to_report_a_conflict() {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let observe = |previous: &Snapshot, head: &str, mergeable: bool| {
        let pull = json!({"number": 7, "title": "Fix", "state": "open", "mergeable": mergeable,
                "head": {"ref": "topic", "sha": head}, "base": {"ref": "main", "sha": "main-1"}});
        let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.record_checks(&pull, Ok(Vec::new()));
        snapshot.normalize(previous, UnixTime::from_seconds(1000));
        let kinds = previous
            .changes(&snapshot, "pr")
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>();
        (snapshot, kinds)
    };
    let (mergeable, _) = observe(&Snapshot::default(), "rev-1", true);
    // Forgejo shows a PR it is still checking as not mergeable.
    let (checking, kinds) = observe(&mergeable, "rev-2", false);
    assert!(kinds.is_empty());
    let (checked, kinds) = observe(&checking, "rev-2", true);
    assert!(kinds.is_empty());
    let (checking, kinds) = observe(&checked, "rev-3", false);
    assert!(kinds.is_empty());
    let (_, kinds) = observe(&checking, "rev-3", false);
    assert_eq!(kinds, [UpdateKind::MergeConflict]);
}

#[test]
fn a_trial_merge_settles_a_forgejo_conflict_at_once() {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let observe = |previous: &Snapshot, mergeable: bool, trial: Option<bool>| {
        let pull = json!({"number": 7, "title": "Fix", "state": "open", "mergeable": mergeable,
                "head": {"ref": "topic", "sha": "rev-1"}, "base": {"ref": "main", "sha": "main-1"}});
        let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.record_checks(&pull, Ok(Vec::new()));
        if let Some(conflicts) = trial {
            let commits = snapshot
                .unsettled_conflict()
                .map(|(head, base)| (head.as_str(), base.as_str()));
            assert_eq!(commits, Some(("rev-1", "main-1")));
            snapshot.settle_conflict(conflicts);
        }
        snapshot.normalize(previous, UnixTime::from_seconds(1000));
        let kinds = previous
            .changes(&snapshot, "pr")
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>();
        (snapshot, kinds)
    };
    let (mergeable, _) = observe(&Snapshot::default(), true, None);
    // Forgejo rechecks the PR against a new base for longer than two polls.
    let (checking, kinds) = observe(&mergeable, false, Some(false));
    assert!(kinds.is_empty());
    let (checking, kinds) = observe(&checking, false, Some(false));
    assert!(kinds.is_empty());
    let (checked, kinds) = observe(&checking, true, None);
    assert!(kinds.is_empty());
    let (_, kinds) = observe(&checked, false, Some(true));
    assert_eq!(kinds, [UpdateKind::MergeConflict]);
}

#[test]
fn forgejo_drafts_report_no_conflicts() {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let pull = json!({"number": 7, "title": "WIP: Fix", "state": "open", "mergeable": false,
            "head": {"ref": "topic", "sha": "rev-1"}, "base": {"ref": "main"}});
    let pull = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
    assert_eq!(pull.conflict, Some(false));
    let mut snapshot = Snapshot::default();
    snapshot.record_checks(&pull, Ok(Vec::new()));
    assert!(Snapshot::default().changes(&snapshot, "pr").is_empty());
}

#[test]
fn a_run_reports_once_when_it_finishes_with_its_failed_steps() {
    let url = "https://forge.example/team/repo/actions/runs/2765";
    let running = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Running));
    assert!(Snapshot::default().changes(&running, url).is_empty());
    let mut failed = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Failed));
    failed.failed_jobs = vec![
        FailedJob {
            name: "audit".into(),
            failure: JobFailure {
                step: Some("Audit".into()),
                ..JobFailure::default()
            },
        },
        FailedJob {
            name: "test".into(),
            failure: JobFailure {
                step: Some("Test".into()),
                ending: Some(JobEnding::CutOff),
                failed_tests: FailedTests {
                    names: vec!["app::login".into()],
                    unlisted: 0,
                },
            },
        },
        FailedJob {
            name: "lint".into(),
            failure: JobFailure::default(),
        },
    ];
    let updates = running.changes(&failed, url);
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::CiCompleted);
    let message = &updates[0].message;
    assert!(
        message.contains(
            "audit (failed step: Audit), test (failed step: Test; the log stops mid-step"
        ) && message.contains("disconnected; failed tests: app::login), lint;"),
        "{message}"
    );
    assert!(failed.run_finished());
    assert!(failed.changes(&failed, url).is_empty());
    let finished = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Finished));
    assert_eq!(Snapshot::default().changes(&finished, url).len(), 1);
    let cancelled = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Cancelled));
    let updates = running.changes(&cancelled, url);
    assert!(
        updates[0].message.starts_with("Run cancelled;"),
        "{updates:?}"
    );
    assert!(cancelled.run_finished());
}

#[test]
fn a_finished_run_reports_another_finish_only_where_the_forge_tells_them_apart() {
    let url = "https://forge.example/team/repo/actions/runs/2765";
    let finished = |finish: Option<&str>| Snapshot {
        finish: finish.map(Into::into),
        ..Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Failed))
    };
    let first = finished(Some("1"));
    assert_eq!(first.changes(&finished(Some("2")), url).len(), 1);
    assert!(first.changes(&finished(Some("1")), url).is_empty());
    assert!(finished(None).changes(&first, url).is_empty());
}

#[test]
fn a_run_update_names_failed_tests_of_realistic_length_and_counts_the_rest() {
    let url = "https://forge.example/team/repo/actions/runs/2765";
    let name = |test: usize| {
        format!(
            "shoal-daemon daemon::workspace::executions::tests::reattachment_requires_identities_{test}"
        )
    };
    let mut failed = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Failed));
    failed.failed_jobs = vec![FailedJob {
        name: "rust".into(),
        failure: JobFailure {
            step: Some("cargo nextest run".into()),
            ending: Some(JobEnding::Reported),
            failed_tests: FailedTests {
                names: (1..=4).map(name).collect(),
                unlisted: 0,
            },
        },
    }];
    let message = &Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Running))
        .changes(&failed, url)[0]
        .message;
    let tests = format!(
        "failed tests: {}, {}, {}, 1 more)",
        name(1),
        name(2),
        name(3)
    );
    assert!(message.contains(&tests), "{message}");
}

#[test]
fn a_run_with_many_failed_jobs_reports_a_bounded_update() {
    let url = "https://forge.example/team/repo/actions/runs/2765";
    let mut failed = Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Failed));
    failed.failed_jobs = (0..5000)
        .map(|index| FailedJob {
            name: format!("shard {index} {}", "x".repeat(1000)),
            failure: JobFailure {
                step: Some("y".repeat(1000)),
                ending: Some(JobEnding::Cancelled),
                failed_tests: FailedTests {
                    names: vec!["z".repeat(1000); 3],
                    unlisted: 0,
                },
            },
        })
        .collect();
    let message = &Snapshot::of(SnapshotKind::Run, Some(SnapshotState::Running))
        .changes(&failed, url)[0]
        .message;
    assert!(message.len() < 8192, "{} bytes", message.len());
    assert!(message.contains("and 4990 more"), "{message}");
}

#[test]
fn head_checks_leave_out_failures_kept_from_an_earlier_head() {
    let mut snapshot = Snapshot {
        head: Some("2".into()),
        ..Snapshot::default()
    };
    for (key, revision) in [("old", "1"), ("new", "2")] {
        let check = Check {
            name: key.into(),
            state: CheckState::Failure,
            revision: revision.into(),
            description: None,
        };
        snapshot.checks.insert(key.into(), check);
    }
    snapshot.errors.insert("CI".into(), "timed out".into());
    let checks: Vec<_> = (snapshot.head_checks())
        .map(|check| (check.name, check.result))
        .collect();
    assert_eq!(checks, [("new".to_owned(), CheckState::Failure)]);
    assert_eq!(snapshot.errors().collect::<Vec<_>>(), [("CI", "timed out")]);
}

#[test]
fn head_checks_keep_the_runs_a_forge_tells_apart_on_the_head() {
    let mut snapshot = Snapshot {
        head: Some("2".into()),
        ..Snapshot::default()
    };
    let runs = [
        ("old", Check::run_revision("1", "null:\"10:00\"")),
        ("new", Check::run_revision("2", "null:\"11:00\"")),
        ("prefix", Check::run_revision("22", "null:\"11:00\"")),
    ];
    for (key, revision) in runs {
        let check = Check {
            name: key.into(),
            state: CheckState::Pending,
            revision,
            description: None,
        };
        snapshot.checks.insert(key.into(), check);
    }
    let checks: Vec<_> = (snapshot.head_checks())
        .map(|check| (check.name, check.result))
        .collect();
    assert_eq!(checks, [("new".to_owned(), CheckState::Pending)]);
}

#[test]
fn a_conflict_kept_from_an_earlier_head_or_base_is_unknown_at_the_new_one() {
    let mut snapshot = Snapshot {
        head: Some("1".into()),
        base: Some("main".into()),
        conflict: Some(true),
        conflict_at: MergeRevision {
            head: Some("1".into()),
            base: Some("main".into()),
        },
        ..Snapshot::default()
    };
    assert_eq!(snapshot.head_conflict(), Some(true));
    snapshot.base = Some("main-2".into());
    assert_eq!(snapshot.head_conflict(), None);
    snapshot.base = Some("main".into());
    snapshot.head = Some("2".into());
    assert_eq!(snapshot.head_conflict(), None);
}

#[test]
fn edits_to_an_items_details_are_reported_together() {
    let details = |details: serde_json::Value| -> Snapshot {
        let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
            "details": details});
        serde_json::from_value::<Snapshot>(record)
            .unwrap()
            .with_state(Some(SnapshotState::Open))
    };
    let before = details(
        json!({"title": "Fix", "body": "Steps", "labels": ["bug", "wip"],
            "assignees": [], "draft": true, "base": "main"}),
    );
    let after = details(json!({"title": "Fix the parser", "body": "Steps\n\nMore",
            "labels": ["bug", "docs"], "assignees": ["alice"], "milestone": "v1",
            "draft": false, "base": "release"}));
    let updates = before.changes(&after, "pr");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].kind, UpdateKind::Edited);
    assert_eq!(
        updates[0].message,
        "Title changed to \"Fix the parser\"; description edited; labels added: docs; \
         labels removed: wip; assignees added: alice; milestone set to v1; \
         marked ready for review; base branch changed to release"
    );
    assert!(after.changes(&after, "pr").is_empty());
    let mut cleared = after.clone();
    cleared.details.as_mut().unwrap().milestone = None;
    assert_eq!(
        after.changes(&cleared, "pr")[0].message,
        "Milestone removed"
    );
    let saved = details(serde_json::Value::Null);
    assert!(saved.details.is_none());
    assert!(saved.changes(&after, "pr").is_empty());
}

#[test]
fn own_edits_are_taken_as_seen_leaving_other_changes_reported() {
    let snapshot = |base: &str, labels: serde_json::Value| -> Snapshot {
        let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
            "details": {"title": "Fix", "body": "", "labels": labels, "assignees": [],
                "base": base}});
        serde_json::from_value::<Snapshot>(record)
            .unwrap()
            .with_state(Some(SnapshotState::Open))
    };
    let mut seen = snapshot("feature", json!([]));
    seen.adopt_edited(&Edited::retarget(&"feature".into(), &"main".into()));
    assert!(seen.changes(&snapshot("main", json!([])), "pr").is_empty());
    let labelled = seen.changes(&snapshot("main", json!(["bug"])), "pr");
    assert_eq!(labelled[0].message, "Labels added: bug");
    let labels = |names: serde_json::Value| snapshot("main", names).details.unwrap();
    let own = Edited {
        before: labels(json!(["bug", "wip"])),
        after: labels(json!(["bug", "docs", "wip"])),
    };
    let mut seen = snapshot("main", json!(["wip"]));
    seen.adopt_edited(&own);
    seen.adopt_edited(&Edited {
        before: labels(json!(["bug", "docs", "wip"])),
        after: labels(json!(["bug", "docs"])),
    });
    let updates = seen.changes(&snapshot("main", json!(["bug", "docs"])), "pr");
    assert_eq!(updates[0].message, "Labels added: bug");
    let mut unobserved = Snapshot::default();
    unobserved.adopt_edited(&Edited::retarget(&"feature".into(), &"main".into()));
    assert!(unobserved.details.is_none());
}

#[test]
fn merged_and_closed_prs_end_activity_only_once_the_space_is_done() {
    use SnapshotState::*;
    let snapshot = |state| Snapshot::of(SnapshotKind::Pr, Some(state));
    assert!(snapshot(Merged).concluded() && snapshot(Closed).concluded());
    assert!(!snapshot(Open).concluded());
    assert!(!snapshot(Merged).activity_ended(false));
    assert!(snapshot(Merged).activity_ended(true));
    assert!(!snapshot(Closed).activity_ended(false));
    assert!(snapshot(Closed).activity_ended(true));
    assert!(!snapshot(Open).activity_ended(true));
}

#[test]
fn a_finished_run_ends_activity_only_once_the_assignment_is_done() {
    use SnapshotState::*;
    let run = |state| Snapshot::of(SnapshotKind::Run, Some(state));
    assert!(!run(Failed).activity_ended(false));
    assert!(run(Failed).activity_ended(true));
    assert!(!run(Running).activity_ended(true));
}

#[test]
fn an_assignee_counts_as_removed_only_once_a_read_lacks_it() {
    let assigned = |logins: &[&str]| Snapshot {
        details: Some(ItemDetails {
            assignees: logins.iter().map(|login| (*login).into()).collect(),
            ..ItemDetails::default()
        }),
        ..Snapshot::default()
    };
    let seen = assigned(&["ann", "Agent"]);
    assert!(seen.assignee_removed(&assigned(&["ann"])));
    assert!(!seen.assignee_removed(&assigned(&["agent", "ann", "bob"])));
    assert!(!seen.assignee_removed(&Snapshot::default()));
}

#[test]
fn a_merged_prs_snapshot_keeps_the_merge_commit_the_forge_reports() {
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let pull = |merged: serde_json::Value| {
        let pull = json!({"number": 7, "title": "Fix", "state": "closed", "merged": true,
            "merge_commit_sha": merged, "head": {"ref": "topic", "sha": "head"},
            "base": {"ref": "main"}});
        let current = forgejo.current(ItemKind::Pr, 7, &pull).unwrap();
        let saved = serde_json::to_string(&Snapshot::item(&current)).unwrap();
        serde_json::from_str::<Snapshot>(&saved).unwrap()
    };
    let merged = pull(json!("squashed"));
    assert_eq!(merged.merge_commit(), Some(&"squashed".into()));
    assert_eq!(merged.base_branch(), Some(&"main".into()));
    assert_eq!(pull(serde_json::Value::Null).merge_commit(), None);
}

fn blocked_issue(blocked_by: Option<&[u64]>) -> Snapshot {
    let mut snapshot = Snapshot {
        details: Some(ItemDetails::default()),
        ..Snapshot::of(SnapshotKind::Issue, Some(SnapshotState::Open))
    };
    if let Some(numbers) = blocked_by {
        snapshot.record_blocked_by(Ok(numbers.iter().map(|n| dependency(*n)).collect()));
    }
    snapshot
}

fn dependency(number: u64) -> Dependency {
    let url = format!("https://forge.example/o/r/issues/{number}");
    Dependency {
        blocker: ItemRef::parse_kind(LinkKind::Issue, &url).unwrap(),
        open: true,
        id: None,
    }
}

#[test]
fn dependencies_added_and_removed_are_reported_naming_the_blocking_item() {
    let seen = blocked_issue(Some(&[2, 1]));
    let next = blocked_issue(Some(&[3, 2]));
    let updates = seen.changes(&next, "issue");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].kind, UpdateKind::Edited);
    assert_eq!(
        updates[0].message,
        "Now blocked by https://forge.example/o/r/issues/3; \
         no longer blocked by https://forge.example/o/r/issues/1"
    );
    assert!(blocked_issue(None).changes(&next, "issue").is_empty());
    assert!(seen.changes(&blocked_issue(None), "issue").is_empty());
}

#[test]
fn a_failed_dependency_read_keeps_the_blocking_items_seen() {
    let seen = blocked_issue(Some(&[1]));
    let mut failed = blocked_issue(None);
    failed.record_blocked_by(Err(anyhow::anyhow!("HTTP 500")));
    failed.normalize(&seen, UnixTime::from_seconds(1000));
    let updates = seen.changes(&failed, "issue");
    let kinds = updates.iter().map(|update| update.kind).collect::<Vec<_>>();
    assert_eq!(kinds, [UpdateKind::LookupFailed]);
    let recovered = blocked_issue(Some(&[1]));
    assert!(failed.changes(&recovered, "issue").is_empty());
}

#[test]
fn own_dependency_changes_are_taken_as_seen_leaving_others_reported() {
    let blocked_by = |numbers: &[u64]| blocked_issue(Some(numbers)).details.unwrap();
    let mut seen = blocked_issue(Some(&[1]));
    seen.adopt_edited(&Edited {
        before: blocked_by(&[1]),
        after: blocked_by(&[2]),
    });
    let next = blocked_issue(Some(&[2, 3]));
    let updates = seen.changes(&next, "issue");
    assert_eq!(
        updates[0].message,
        "Now blocked by https://forge.example/o/r/issues/3"
    );
}

#[test]
fn a_dependency_shoal_adds_or_removes_is_taken_as_seen() {
    let url = |number: u64| dependency(number).blocker.url().to_owned();
    let mut seen = blocked_issue(Some(&[1]));
    seen.adopt_edited(&Edited::dependency(&url(2), true));
    seen.adopt_edited(&Edited::dependency(&url(1), false));
    assert!(seen.changes(&blocked_issue(Some(&[2])), "issue").is_empty());
}

#[test]
fn an_own_dependency_named_by_another_scheme_is_no_change_on_the_next_poll() {
    let http = |numbers: &[u64]| {
        let mut snapshot = blocked_issue(Some(&[]));
        let dependencies = (numbers.iter()).map(|number| {
            let url = format!("http://forge.example/o/r/issues/{number}");
            Dependency {
                blocker: ItemRef::parse_kind(LinkKind::Issue, &url).unwrap(),
                open: true,
                id: None,
            }
        });
        snapshot.record_blocked_by(Ok(dependencies.collect()));
        snapshot
    };
    let mut seen = http(&[1]);
    let own = "https://forge.example/o/r/issues/2";
    seen.adopt_edited(&Edited::dependency(own, true));
    let updates = seen.changes(&http(&[1, 2]), "issue");
    assert!(updates.is_empty(), "{updates:?}");
}

#[test]
fn a_local_conflict_is_reported_again_only_once_its_files_change() {
    let observe = |previous: &Snapshot, head: &str, base: &str, conflict: Option<&str>| {
        let mut snapshot = Snapshot::merge_check(Ok(MergeCheck {
            head: head.into(),
            base: base.into(),
            conflict: conflict.map(Into::into),
        }));
        snapshot.normalize(previous, UnixTime::from_seconds(1000));
        let messages = (previous.changes(&snapshot, "branch").into_iter())
            .map(|update| update.message)
            .collect::<Vec<_>>();
        (snapshot, messages)
    };
    let one = "Changed on both sides with main: a.rs";
    let two = "Changed on both sides with main: a.rs, b.rs";
    let (first, messages) = observe(&Snapshot::default(), "h1", "m1", Some(one));
    assert_eq!(messages, [one]);
    let (moved, messages) = observe(&first, "h1", "m2", Some(one));
    assert!(messages.is_empty(), "{messages:?}");
    let (pushed, messages) = observe(&moved, "h2", "m2", Some(one));
    assert!(messages.is_empty(), "{messages:?}");
    let (gained, messages) = observe(&pushed, "h2", "m3", Some(two));
    assert_eq!(messages, [two]);
    let (lost, messages) = observe(&gained, "h2", "m4", Some(one));
    assert_eq!(messages, [one]);
    let (cleared, messages) = observe(&lost, "h3", "m4", None);
    assert!(messages.is_empty(), "{messages:?}");
    let (_, messages) = observe(&cleared, "h3", "m5", Some(one));
    assert_eq!(messages, [one]);
}

#[test]
fn local_merge_checks_report_changed_failures_and_failures_after_success() {
    let mut previous = Snapshot::default();
    let mut now = UnixTime::from_seconds(1000);
    for (error, report, elapsed) in [
        (Some("timeout"), true, Duration::ZERO),
        (Some("timeout"), false, FAILURE_REPORT_INTERVAL * 2),
        (Some("permission denied"), true, Duration::ZERO),
        (None, false, Duration::ZERO),
        (Some("permission denied"), true, Duration::ZERO),
    ] {
        now = now + elapsed;
        let mut next = Snapshot::merge_check(match error {
            Some(message) => Err(anyhow::anyhow!(message)),
            None => Ok(MergeCheck {
                head: "h1".into(),
                base: "m1".into(),
                conflict: None,
            }),
        });
        next.normalize(&previous, now);
        let updates = previous.changes(&next, "branch");
        assert_eq!(updates.len(), usize::from(report), "{error:?}: {updates:?}");
        if report {
            assert_eq!(updates[0].kind, UpdateKind::LookupFailed);
        }
        previous = next;
    }
}

#[test]
fn a_failed_local_check_keeps_the_conflict_it_reported() {
    let check = |head: &str, base: &str| {
        Snapshot::merge_check(Ok(MergeCheck {
            head: head.into(),
            base: base.into(),
            conflict: Some("Conflicts with main: a.rs".into()),
        }))
    };
    let now = UnixTime::from_seconds(1000);
    let mut reported = check("h1", "m1");
    reported.normalize(&Snapshot::default(), now);
    let mut failed = Snapshot::merge_check(Err(anyhow::anyhow!("timed out")));
    failed.normalize(&reported, now);
    let mut again = check("h1", "m2");
    again.normalize(&failed, now);
    let kinds = (failed.changes(&again, "branch").iter())
        .map(|update| update.kind)
        .collect::<Vec<_>>();
    assert!(kinds.is_empty(), "{kinds:?}");
}

#[test]
fn a_put_off_local_check_reports_nothing_and_keeps_what_was_seen() {
    let now = UnixTime::from_seconds(1000);
    let mut seen = Snapshot::merge_check(Ok(MergeCheck {
        head: "h1".into(),
        base: "m1".into(),
        conflict: Some("Conflicts with main: a.rs".into()),
    }));
    seen.normalize(&Snapshot::default(), now);
    let mut put_off = Snapshot::merge_check_put_off();
    put_off.normalize(&seen, now);
    assert!(seen.changes(&put_off, "branch").is_empty());
    assert_eq!(put_off.head_conflict(), seen.head_conflict());
    assert!(put_off.errors().next().is_none());
}

#[test]
fn a_pr_merged_at_its_head_only() {
    let merged_at = |state, head: &str| {
        let mut snapshot = rest_snapshot("aaaa", false, &[]);
        snapshot.state = Some(state);
        snapshot.merged_at(&CommitId::from(head))
    };
    assert!(merged_at(SnapshotState::Merged, "aaaa"));
    assert!(!merged_at(SnapshotState::Merged, "bbbb"));
    assert!(!merged_at(SnapshotState::Closed, "aaaa"));
}

#[test]
fn only_a_head_in_the_pr_repository_names_a_local_branch() -> Result<()> {
    let repo = ForgeRepo::parse("https://forge.example/team/repo")?;
    for (source, expected) in [("team/repo", Some("topic")), ("fork/repo", None)] {
        let pull = json!({"number":7,"title":"Fix","state":"open",
            "head":{"ref":"topic","sha":"head","repo":{"full_name":source}},
            "base":{"ref":"main"}});
        let current = repo.current(ItemKind::Pr, 7, &pull)?;
        let snapshot = Snapshot::pull(&repo, &current);
        assert_eq!(snapshot.local_head_branch, expected.map(Into::into));
        assert_eq!(snapshot.kept().local_head_branch, None);
    }
    Ok(())
}

#[test]
fn the_first_read_of_a_source_a_migration_added_reports_none_of_its_entries() {
    let mut migrated = Snapshot::default();
    migrated.unread_sources.insert("inline".into());
    let mut read = Snapshot::default();
    read.record_comments("inline", Ok(vec![("4".into(), "Why?".into())]));
    read.record_comments("reviews", Ok(vec![("5".into(), "lgtm".into())]));
    read.normalize(&migrated, UnixTime::from_seconds(1000));
    let updates = migrated.changes(&read, "pr");
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert!(
        updates[0].message.starts_with("1 new review;"),
        "{}",
        updates[0].message
    );
    assert!(read.unread_sources.is_empty());

    let mut failed = Snapshot::default();
    failed.record_comments("inline", Err(anyhow::anyhow!("HTTP 500")));
    failed.normalize(&migrated, UnixTime::from_seconds(1000));
    assert_eq!(failed.unread_sources, migrated.unread_sources);
}
