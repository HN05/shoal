use super::*;
use crate::daemon::{FindingCode, FindingThread, ThreadRecords as _};
use crate::reviews::{Severity, Verdict};
use crate::stand_in::StandInRecords;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::code::{CodeAt, Lines};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::threads::Outcome;
use shoal_store::Store;
use shoal_store::Write;
use shoal_store::transitions::Transition;

async fn store(directory: &tempfile::TempDir) -> Store {
    crate::stand_in::store(directory.path().join("state.sqlite3"), "work").await
}

fn records() -> StandInRecords {
    StandInRecords {
        workspace: "work",
        name: "fix-login",
        threads: Default::default(),
    }
}

struct Reopened {
    thread: ItemNumber,
    reason: String,
}

fn submit_with(
    tx: &Write<'_>,
    records: &StandInRecords,
    id: ReviewId,
    (findings, reopened): (u32, Vec<Reopened>),
) -> Result<Transition<ReviewState>> {
    let (workspace, reviewer) = (SpaceId::from("work"), SpaceId::from("reviewer"));
    for line in 1..=findings {
        let code = FindingCode {
            commit: "head".into(),
            at: CodeAt {
                path: "src/a.rs".into(),
                lines: Some(Lines {
                    start: line - 1,
                    end: line + 1,
                }),
                blob: None,
            },
            snippet: None,
        };
        let finding = FindingThread {
            review: id,
            reviewer: &reviewer,
            workspace: &workspace,
            severity: Severity::ShouldFix,
            title: &format!("Problem {line}"),
            body: "It breaks.",
            code: std::slice::from_ref(&code),
        };
        records.open_finding(tx, &finding)?;
    }
    for reopen in reopened {
        if let Some(thread) = records.fixed_finding(&tx.read(), &workspace, reopen.thread)? {
            reopens::hold(tx, id, thread, &reopen.reason);
        }
    }
    let submitted = Submitted {
        commits: None,
        summary: Some("Two problems."),
        approve: false,
    };
    let now = UnixTime::from_seconds(3);
    submit(tx, records, id, &workspace, &submitted, now)
}

fn requested(tx: &Write<'_>, target: &ReviewTarget, head: &str) -> Result<ReviewId> {
    requested_from(tx, &SpaceId::from("reviewer"), target, head)
}

fn requested_from(
    tx: &Write<'_>,
    reviewer: &SpaceId,
    target: &ReviewTarget,
    head: &str,
) -> Result<ReviewId> {
    let (head, base) = (CommitId::from(head), CommitId::from("base"));
    let commits = Commits {
        head: &head,
        base: &base,
    };
    let agent = Agent::from("claude");
    let now = UnixTime::from_seconds(1);
    request(
        tx,
        &SpaceId::from("work"),
        target,
        (reviewer, &agent),
        commits,
        now,
    )
}

#[tokio::test]
async fn findings_open_threads_and_a_later_review_reopens_a_fix_still_present() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let first = requested(tx, &ReviewTarget::Workspace, "one")?;
            let submitted = submit_with(tx, &records, first, (2, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            let again = submit_with(tx, &records, first, (0, Vec::new()))?;
            assert_eq!(again, Transition::Stale(ReviewState::Finished));
            let review = load(&tx.read(), &records, first)?.unwrap();
            assert_eq!(review.workspace, "fix-login");
            assert_eq!(review.state, ReviewState::Finished);
            assert_eq!(review.verdict, Some(Verdict::RequestChanges));
            assert!(review.threads.iter().all(|thread| !thread.held));
            let numbers: Vec<String> = (review.threads.iter())
                .map(|thread| thread.finding_line())
                .collect();
            assert_eq!(
                numbers,
                [
                    "s1/t1 should-fix at src/a.rs:1-2: Problem 1",
                    "s1/t2 should-fix at src/a.rs:2-3: Problem 2"
                ]
            );
            let [fixed, wrong] = [review.threads[0].number, review.threads[1].number];
            records.resolve(fixed, Some(Outcome::Fixed));
            let reason = "Checked".to_owned();
            records.resolve(wrong, Some(Outcome::FalsePositive { reason }));

            let second = requested(tx, &ReviewTarget::Workspace, "two")?;
            let still = |thread| Reopened {
                thread,
                reason: "Still breaks.".into(),
            };
            let checked = (0, vec![still(fixed), still(wrong)]);
            let submitted = submit_with(tx, &records, second, checked)?;
            assert_eq!(submitted, Transition::Moved);
            let review = load(&tx.read(), &records, second)?.unwrap();
            let reopened: Vec<_> = review.reopened.iter().map(|thread| thread.number).collect();
            assert_eq!(reopened, [fixed]);
            assert_eq!(review.unresolved().count(), 1);

            let listed = list(&tx.read(), &records, &["work".into()])?;
            assert_eq!(
                listed.iter().map(|review| review.id).collect::<Vec<_>>(),
                [second, first]
            );
            let status = latest_status(&tx.read(), &records, &SpaceId::from("work"))?.unwrap();
            assert_eq!((status.id, status.unresolved), (second, 1));
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn removing_the_workspace_deletes_its_reviews() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let first = requested(tx, &ReviewTarget::Workspace, "one")?;
            let submitted = submit_with(tx, &records, first, (1, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            let fixed = records.threads.lock().unwrap()[0].number;
            records.resolve(fixed, Some(Outcome::Fixed));
            let second = requested(tx, &ReviewTarget::Workspace, "two")?;
            let reopened = Reopened {
                thread: fixed,
                reason: "Still.".into(),
            };
            let submitted = submit_with(tx, &records, second, (0, vec![reopened]))?;
            assert_eq!(submitted, Transition::Moved);
            shoal_store::test_support::seeds::forget_space(tx, &"work".into())?;
            Ok(())
        })
        .await
        .unwrap();
    let state = store.state();
    let left =
        state.all::<records::ReviewKind>().count() + state.all::<reopens::ReopenKind>().count();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn submitting_a_cancelled_review_records_nothing_and_is_refused_by_its_state() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let id = requested(tx, &ReviewTarget::Workspace, "head")?;
            assert_eq!(
                cancel(tx, &records, id, None, UnixTime::from_seconds(3))?,
                Transition::Moved
            );
            let submitted = submit_with(tx, &records, id, (1, Vec::new()))?;
            assert_eq!(submitted, Transition::Stale(ReviewState::Cancelled));
            let review = load(&tx.read(), &records, id)?.unwrap();
            assert_eq!((review.summary, review.verdict), (None, None));
            let refused = ensure_moved(submitted).unwrap_err().to_string();
            assert!(refused.contains("is cancelled"), "{refused}");
            Ok(())
        })
        .await
        .unwrap();
}

#[test]
fn a_request_whose_review_is_gone_is_refused_as_gone() {
    let refused = ensure_moved(Transition::Gone).unwrap_err().to_string();
    assert!(refused.contains("gone"), "{refused}");
    assert!(ensure_moved(Transition::Moved).is_ok());
}

#[tokio::test]
async fn a_reviewer_writes_one_review_at_a_time_and_the_newest_shows_while_it_does() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let first = requested(tx, &ReviewTarget::Workspace, "one")?;
            assert_eq!(reviewing(&tx.state(), &"reviewer".into()), Some(first));
            let refused = requested(tx, &ReviewTarget::Workspace, "other").unwrap_err();
            assert!(
                refused.to_string().contains("still writing s1/review1"),
                "{refused}"
            );
            let status = latest_status(&tx.read(), &records, &SpaceId::from("work"))?.unwrap();
            assert_eq!((status.id, status.status.as_str()), (first, "reviewing"));
            let submitted = submit_with(tx, &records, first, (0, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            assert_eq!(reviewing(&tx.state(), &"reviewer".into()), None);
            let second = requested(tx, &ReviewTarget::Workspace, "two")?;
            let rows = by_reviewers(&tx.state(), &records, &SpaceId::from("work"));
            let rows: Vec<_> = (rows.iter())
                .map(|row| (row.id, row.state, row.head.clone()))
                .collect();
            assert_eq!(
                rows,
                [
                    (second, ReviewState::Pending, Some("two".into())),
                    (first, ReviewState::Finished, Some("one".into())),
                ]
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_review_a_reviewer_writes_holds_back_its_spaces_until_told_and_ended() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let id = requested(tx, &ReviewTarget::Workspace, "one")?;
            for space in ["work", "reviewer"] {
                let written = written_by_reviewers(&tx.state(), &[SpaceId::from(space)]);
                assert_eq!(written, Some(id), "{space}");
            }
            assert_eq!(
                written_by_reviewers(&tx.state(), &[SpaceId::from("other")]),
                None
            );
            assert!(!untold(&tx.state(), id));
            set_untold(tx, id, true);
            assert!(untold(&tx.state(), id));
            set_untold(tx, id, false);
            assert!(!untold(&tx.state(), id));
            let submitted = submit_with(tx, &records, id, (0, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            assert_eq!(
                written_by_reviewers(&tx.state(), &[SpaceId::from("work")]),
                None
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reviewer_continues_a_review_only_once_told_of_it() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let reviewer = SpaceId::from("reviewer");
            let id = requested(tx, &ReviewTarget::Workspace, "one")?;
            set_untold(tx, id, true);
            assert_eq!(continue_message(&tx.state(), &reviewer), None);
            set_untold(tx, id, false);
            let message = continue_message(&tx.state(), &reviewer).unwrap();
            assert!(message.contains("review1"), "{message}");
            Ok(())
        })
        .await
        .unwrap();
}

fn requested_series(tx: &Write<'_>, series: &str, commits: &[&str]) -> Result<ReviewId> {
    let commits: Vec<SeriesCommit> = (commits.iter())
        .map(|commit| SeriesCommit {
            commit: (*commit).into(),
            parent: format!("{commit}-parent").as_str().into(),
            subject: format!("Commit {commit}"),
            patch_id: format!("patch-{commit}"),
        })
        .collect();
    let (space, agent) = (SpaceId::from("reviewer"), Agent::from("claude"));
    let (head, base) = (CommitId::from(series), CommitId::from("base"));
    let series = Commits {
        head: &head,
        base: &base,
    };
    let now = UnixTime::from_seconds(1);
    let target = ReviewTarget::Workspace;
    let work = SpaceId::from("work");
    request_series(
        tx,
        &work,
        &target,
        (&space, &agent),
        (series, &commits),
        now,
    )
}

#[tokio::test]
async fn a_series_records_a_review_of_each_commit_written_in_order_and_cancelled_as_one() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let reviewer = SpaceId::from("reviewer");
            let lead = requested_series(tx, "s", &["one", "two", "three"])?;
            let pending = all_reviewing(&tx.state(), &reviewer);
            assert_eq!(pending.len(), 3);
            assert_eq!(reviewing(&tx.state(), &reviewer), Some(lead));
            let second = load(&tx.read(), &records, pending[1])?.unwrap();
            let part = second.part.clone().unwrap();
            assert_eq!((part.lead, part.position, part.count), (lead, 2, 3));
            assert_eq!(second.head, Some("two".into()));
            assert_eq!(second.base, Some("two-parent".into()));
            assert_eq!(second.asked_head(), Some(&"s".into()));
            assert_eq!(part.base, "base");
            let submitted = submit_with(tx, &records, lead, (0, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            assert_eq!(reviewing(&tx.state(), &reviewer), Some(pending[1]));
            let refused = requested(tx, &ReviewTarget::Workspace, "other").unwrap_err();
            assert!(refused.to_string().contains("still writing"), "{refused}");
            assert!(!ends_request(&tx.state(), lead));
            let cancelled = cancel(tx, &records, pending[1], None, UnixTime::from_seconds(4))?;
            assert_eq!(cancelled, Transition::Moved);
            assert!(ends_request(&tx.state(), pending[1]));
            assert_eq!(state(&tx.state(), pending[2]), Some(ReviewState::Cancelled));
            assert_eq!(state(&tx.state(), lead), Some(ReviewState::Finished));
            assert_eq!(reviewing(&tx.state(), &reviewer), None);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_workspace_numbers_its_reviews_from_1_in_the_order_they_begin() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let reviewer = SpaceId::from("reviewer");
            requested_series(tx, "s", &["one", "two", "three"])?;
            let pending = all_reviewing(&tx.state(), &reviewer);
            let work = SpaceId::from("work");
            let found: Vec<Option<ReviewId>> = (1..=4)
                .map(|number| numbered(&tx.state(), &work, number))
                .collect();
            assert_eq!(
                found,
                [Some(pending[0]), Some(pending[1]), Some(pending[2]), None]
            );
            Ok(())
        })
        .await
        .unwrap();
}

fn reviewer_space(tx: &Write<'_>) -> Result<SpaceId> {
    let path = std::path::Path::new("/reviewer");
    let reviewer = shoal_protocol::test_support::workspace("reviewer", "repo", "reviewer", path);
    shoal_store::test_support::seeds::workspace(tx, &reviewer)?;
    Ok(reviewer.id)
}

#[tokio::test]
async fn a_wake_records_no_review_for_a_reviewer_influenced_since_the_request_found_it() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let first = requested(tx, &ReviewTarget::Workspace, "one")?;
            let submitted = submit_with(tx, &records(), first, (0, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            let (space, agent) = (SpaceId::from("reviewer"), Agent::from("claude"));
            let (head, base) = (CommitId::from("two"), CommitId::from("base"));
            let woken = |tx: &Write<'_>| {
                let commits = Commits {
                    head: &head,
                    base: &base,
                };
                let now = UnixTime::from_seconds(4);
                let work = SpaceId::from("work");
                wake(
                    tx,
                    &work,
                    &ReviewTarget::Workspace,
                    (&space, &agent),
                    (commits, None),
                    now,
                )
            };
            let influence = influences::StoredInfluence {
                kind: crate::reviews::InfluenceKind::Message,
                by: SpaceId::from("work"),
                at: UnixTime::from_seconds(3),
                reviews: Vec::new(),
                copy_of: None,
            };
            influences::record(tx, &reviewer_space(tx)?, influence);
            assert_eq!(woken(tx)?, None);
            assert_eq!(reviewing(&tx.state(), &space), None);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reviewer_s_agreement_brings_its_earlier_influences_into_each_review_of_the_finding() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    store
        .write(|tx| {
            let records = records();
            let first = requested(tx, &ReviewTarget::Workspace, "one")?;
            let submitted = submit_with(tx, &records, first, (1, Vec::new()))?;
            assert_eq!(submitted, Transition::Moved);
            let finding = load(&tx.read(), &records, first)?.unwrap().threads[0].clone();
            records.resolve(finding.number, Some(Outcome::Fixed));
            let reviewer = reviewer_space(tx)?;
            let influence = influences::StoredInfluence {
                kind: crate::reviews::InfluenceKind::Message,
                by: SpaceId::from("work"),
                at: UnixTime::from_seconds(3),
                reviews: Vec::new(),
                copy_of: None,
            };
            influences::record(tx, &reviewer, influence);
            set_vouched(tx, first, 1);
            let other = other_reviewer(tx)?;
            let second = requested_from(tx, &other, &ReviewTarget::Workspace, "two")?;
            let reopened = Reopened {
                thread: finding.number,
                reason: "Still breaks.".into(),
            };
            let submitted = submit_with(tx, &records, second, (0, vec![reopened]))?;
            assert_eq!(submitted, Transition::Moved);

            let forwarded = influences::record_reviewer_agreement(tx, first, finding.id, &other);
            assert!(forwarded.is_err());
            influences::record_reviewer_agreement(tx, first, finding.id, &reviewer)?;
            let during = |space: &SpaceId, review| {
                influences::during(influences::of_reviewer(&tx.state(), space), review).count()
            };
            assert_eq!((during(&reviewer, first), during(&other, second)), (1, 1));
            let vouched = stored(&tx.state(), first).map(|review| review.vouched);
            assert_eq!(vouched, Some(0));
            Ok(())
        })
        .await
        .unwrap();
}

fn other_reviewer(tx: &Write<'_>) -> Result<SpaceId> {
    let path = std::path::Path::new("/other");
    let other = shoal_protocol::test_support::workspace("other", "repo", "other", path);
    shoal_store::test_support::seeds::workspace(tx, &other)?;
    Ok(other.id)
}

#[tokio::test]
async fn a_review_from_the_forge_without_its_author_there_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let store = store(&directory).await;
    let stored: records::StoredReview = serde_json::from_value(serde_json::json!({
        "id": 9, "workspace_id": "work", "number": 9, "target": {"kind": "workspace"},
        "opener": "forge", "opener_id": "00000000-0000-0000-0000-000000000000",
        "state": "finished", "verdict": "approve", "created_at": 1, "ended_at": 3,
    }))
    .unwrap();
    let refused = review(&store.state(), &records(), &stored).unwrap_err();
    assert!(refused.to_string().contains("names no author"), "{refused}");
}
