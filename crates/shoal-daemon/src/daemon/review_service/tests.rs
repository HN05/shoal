use crate::time::UnixTime;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::references::WrittenIn;
use std::sync::Arc;

use super::*;
use crate::model::Workspace;
use crate::{
    daemon::test_support::{manager, repository},
    reviews::{Review, ReviewId, ReviewTarget},
};
use shoal_reviews::store;
use shoal_store::transitions::Transition;

struct Fixture {
    _root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
}

/// A daemon with one workspace in a registered repository, and the agent
/// `fake`.
async fn fixture() -> Fixture {
    let (root, manager) = manager().await;
    let fake = "[agents.profiles.fake]\ncommand = ['true']\n";
    crate::daemon::test_support::configure(&manager, fake).await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    Fixture {
        _root: root,
        manager,
        workspace,
    }
}

/// The frames the daemon answers `method` with, and the JSON their review
/// pieces join into.
async fn serve_pieces(manager: &Arc<Manager>, method: serde_json::Value) -> (usize, String) {
    let pages = crate::daemon::tests::serve_pages(manager, method).await;
    let pieces = pages.iter().flat_map(|page| page.as_array().unwrap());
    let json = pieces.map(|piece| piece.as_str().unwrap()).collect();
    (pages.len(), json)
}

/// Finish review after review of the workspace, each with `findings`
/// findings whose body is `body`, returning their IDs.
async fn finished_reviews(
    manager: &Manager,
    workspace: &SpaceId,
    count: usize,
    findings: usize,
    body: &str,
) -> Vec<ReviewId> {
    let (id, body) = (workspace.to_owned(), body.to_owned());
    manager
        .store
        .write(move |tx| {
            let mut ids = Vec::new();
            for _ in 0..count {
                let (head, base) = ("head".into(), "base".into());
                let commits = store::Commits {
                    head: &head,
                    base: &base,
                };
                let (space, agent) = (SpaceId::from("reviewer"), "absent".into());
                let reviewer = (&space, &agent);
                let target = ReviewTarget::Workspace;
                let now = UnixTime::from_seconds(1);
                let review = store::request(tx, &id, &target, reviewer, commits, now)?;
                let code = shoal_reviews::daemon::FindingCode {
                    commit: "head".into(),
                    at: shoal_protocol::code::CodeAt {
                        path: "a".into(),
                        lines: Some(shoal_protocol::code::Lines { start: 0, end: 1 }),
                        blob: None,
                    },
                    snippet: None,
                };
                let records = super::ReviewRecords;
                for _ in 0..findings {
                    let finding = shoal_reviews::daemon::FindingThread {
                        review,
                        reviewer: reviewer.0,
                        workspace: &id,
                        severity: shoal_protocol::reviews::Severity::Nit,
                        title: "Long",
                        body: &body,
                        code: std::slice::from_ref(&code),
                    };
                    records.open_finding(tx, &finding)?;
                }
                let submitted = store::Submitted {
                    commits: None,
                    summary: Some("Long."),
                    approve: false,
                };
                let now = UnixTime::from_seconds(3);
                let submitted = store::submit(tx, &records, review, &id, &submitted, now)?;
                assert_eq!(submitted, Transition::Moved);
                ids.push(review);
            }
            Ok(ids)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_long_listing_spans_several_frames() {
    let fixture = fixture().await;
    let manager = fixture.manager.clone();
    finished_reviews(&manager, &fixture.workspace.id, 30, 1, &"x".repeat(4096)).await;
    let method = serde_json::json!({"list_reviews": {"workspace": fixture.workspace.id}});
    let (frames, json) = serve_pieces(&manager, method).await;
    assert!(frames > 1, "{frames}");
    let listed: Vec<Review> = serde_json::from_str(&json).unwrap();
    assert_eq!(listed.len(), 30);
}

#[tokio::test]
async fn one_review_larger_than_a_frame_is_shown_whole() {
    let fixture = fixture().await;
    let manager = fixture.manager.clone();
    let body = "y".repeat(shoal_protocol::threads::MAX_POST_LEN);
    finished_reviews(&manager, &fixture.workspace.id, 1, 9, &body).await;
    let workspace = SpaceSelector::id(&fixture.workspace.id);
    let method = serde_json::json!({"show_review": {"workspace": workspace, "number": 1}});
    let (frames, json) = serve_pieces(&manager, method).await;
    assert!(frames > 1, "{frames}");
    let review: Review = serde_json::from_str(&json).unwrap();
    assert_eq!(review.threads.len(), 9);
}

/// A request of a review of `workspace`'s work by the agent `fake`, as
/// `shoal review request` asks it from that workspace, whose new reviewer
/// starts.
async fn request(manager: &Arc<Manager>, workspace: &Workspace) -> anyhow::Result<Review> {
    let requested = asked(manager, workspace).await?;
    if let Some(start) = requested.start {
        super::start_reviewer(manager, start).await?;
    }
    Ok(requested.review)
}

/// A review request of `workspace`'s work by its own process, whose
/// reviewer's agent the test does not start.
async fn asked(
    manager: &Arc<Manager>,
    workspace: &Workspace,
) -> anyhow::Result<shoal_reviews::request::Requested> {
    asked_of(manager, workspace, Some("fake")).await
}

/// As [`asked`], by the agent `agent` where it names one.
async fn asked_of(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    agent: Option<&str>,
) -> anyhow::Result<shoal_reviews::request::Requested> {
    requested_with(manager, workspace, |request| {
        request.agent = agent.map(Into::into);
    })
    .await
}

async fn requested_with(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    ask: impl FnOnce(&mut shoal_protocol::reviews::ReviewRequest),
) -> anyhow::Result<shoal_reviews::request::Requested> {
    use shoal_protocol::reviews::{RequestTarget, ReviewRequest};
    let mut request = ReviewRequest {
        target: RequestTarget::Space {
            space: SpaceSelector::id(&workspace.id),
        },
        agent: None,
        model: Default::default(),
        agent_settings: Default::default(),
        fresh: false,
        publish: false,
    };
    ask(&mut request);
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&workspace.id));
    manager
        .reviews
        .request(manager.as_ref(), &caller, request)
        .await
}

/// Commit an empty change named `name` in `workspace`; its new HEAD.
fn commit(workspace: &Workspace, name: &str) -> String {
    let path = &workspace.path;
    shoal_core::test_support::git(path, &["commit", "--allow-empty", "-qm", name]);
    shoal_core::test_support::git(path, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// What the reviewer in the space `reviewer` writes as its `shoal`
/// commands send it: one nit, then the submit.
async fn write_review(manager: &Arc<Manager>, reviewer: &Workspace) {
    use crate::protocol::{ReviewMethod, ThreadMethod};
    use shoal_protocol::code::{Lines, NewCodeRef};
    use shoal_protocol::threads::ThreadOpening;
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&reviewer.id));
    let opening = ThreadOpening {
        body: Some("Name it.".into()),
        code: vec![NewCodeRef {
            path: reviewer.path.join("tracked"),
            lines: Some(Lines { start: 0, end: 1 }),
            contents: None,
        }],
        severity: Some(crate::reviews::Severity::Nit),
        ..ThreadOpening::named("Unclear")
    };
    let requests = [
        ThreadMethod::OpenThread {
            opening,
            kind: None,
            to: None,
            from: None,
            written_in: WrittenIn::HERE,
        }
        .into(),
        ReviewMethod::SubmitReview {
            workspace: None,
            approve: false,
            summary: Some("One nit.".into()),
        }
        .into(),
    ];
    let server = crate::daemon::tests::server(manager.clone());
    for request in requests {
        (crate::daemon::requests::handle(&server, request, &caller, None))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_prompt_from_the_reviewed_workspace_steers_a_new_reviewer() {
    use shoal_protocol::config::modes::ModeName;
    use shoal_protocol::reviews::InfluenceKind;

    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let workspace = SpaceSelector::id(&fixture.workspace.id);
    let caller = crate::daemon::test_support::caller_in(&workspace);
    let launch = Launch {
        agent: Some("fake".into()),
        mode: Some(ModeName::REVIEW),
        prompt: Some("Focus on the migration".into()),
        ..Launch::default()
    };
    manager
        .spaces
        .launch(&manager.daemon(), launch, LaunchSource::Manual, &caller)
        .await
        .unwrap();

    let review = manager
        .reviews
        .latest(&**manager, &workspace)
        .await
        .unwrap();
    let [influence] = review.influences.as_slice() else {
        panic!("{:?}", review.influences);
    };
    assert_eq!(influence.by.id, fixture.workspace.id);
    assert_eq!(influence.kind, InfluenceKind::Task);
    assert!(review.steered(), "{review:?}");
}

#[tokio::test]
async fn a_request_starts_a_reviewer_below_the_workspace_at_its_head() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    let head = commit(&fixture.workspace, "one");
    let review = request(manager, &fixture.workspace).await.unwrap();
    assert_eq!(review.state, crate::reviews::ReviewState::Pending);
    assert_eq!(
        review.head.as_ref().map(|head| head.as_str()),
        Some(head.as_str())
    );
    let reviewer = review.reviewer().unwrap().id.clone();
    let space = manager.spaces.workspace_by_id(&reviewer).await.unwrap();
    assert_eq!(
        space.parent.as_ref().map(|parent| &parent.id),
        Some(&fixture.workspace.id)
    );
    assert_eq!(space.branch(), None);
    assert_eq!(space.at().map(|at| at.commit.as_str()), Some(head.as_str()));
    // A request of the commit it reviews returns its review.
    let again = request(manager, &fixture.workspace).await.unwrap();
    assert_eq!(again.id, review.id);
    // One of another commit waits for it.
    commit(&fixture.workspace, "two");
    let refused = request(manager, &fixture.workspace).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains(&format!("still writing {}", review.selector())),
        "{refused:#}"
    );
}

/// The reviewer's workspace `id` with its worktree, which its preparation
/// creates; the test's fake workers take no step of it.
async fn prepared(manager: &Arc<Manager>, id: &SpaceId) -> Workspace {
    let selector = SpaceSelector::id(id);
    (manager.spaces)
        .create_pending_worktree(&*manager.daemon(), &selector, None)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_request_returns_its_review_while_its_reviewer_waits_for_its_worktree() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let review = request(manager, &fixture.workspace).await.unwrap();
    let reviewer = review.reviewer().unwrap().id.clone();
    let space = manager.spaces.workspace_by_id(&reviewer).await.unwrap();
    assert!(space.checkout.is_pending(), "{space:?}");
    assert!(!space.path.exists(), "{}", space.path.display());
    let entries = manager.agents.queue_entries(&**manager).await.unwrap();
    let queued = entries.iter().any(|entry| entry.space() == Some(&reviewer));
    assert!(queued, "{entries:?}");

    let workspace = SpaceSelector::id(&fixture.workspace.id);
    let method = serde_json::json!({"list_reviews": {"workspace": workspace}});
    let (_, json) = serve_pieces(manager, method).await;
    let listed: Vec<Review> = serde_json::from_str(&json).unwrap();
    let listed: Vec<_> = listed
        .iter()
        .map(|review| (review.id, review.state))
        .collect();
    assert_eq!(listed, [(review.id, crate::reviews::ReviewState::Pending)]);
    let method = serde_json::json!({"show_review": {"workspace": workspace}});
    let (_, json) = serve_pieces(manager, method).await;
    let shown: Review = serde_json::from_str(&json).unwrap();
    assert_eq!(shown.id, review.id);

    // The preparation creates the worktree at the reviewed commit.
    let space = prepared(manager, &reviewer).await;
    let head = shoal_core::test_support::git(&space.path, &["rev-parse", "HEAD"]);
    assert_eq!(
        Some(head.trim()),
        review.head.as_ref().map(|head| head.as_str())
    );
}

mod preparation;

#[tokio::test]
async fn a_wake_before_the_reviewers_worktree_exists_creates_it_at_the_new_head() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let first = request(manager, &fixture.workspace).await.unwrap();
    (manager
        .reviews
        .cancel(manager.as_ref(), None, Some(first.id), None))
    .await
    .unwrap();
    let head = commit(&fixture.workspace, "two");
    let woken = request(manager, &fixture.workspace).await.unwrap();
    assert_eq!(woken.reviewer(), first.reviewer());
    let reviewer = woken.reviewer().unwrap().id.clone();
    let space = manager.spaces.workspace_by_id(&reviewer).await.unwrap();
    assert_eq!(space.at().map(|at| at.commit.as_str()), Some(head.as_str()));
    let space = prepared(manager, &reviewer).await;
    let created = shoal_core::test_support::git(&space.path, &["rev-parse", "HEAD"]);
    assert_eq!(created.trim(), head);
}

#[tokio::test]
async fn a_request_while_its_reviewer_creates_its_worktree_starts_a_new_reviewer() {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let first = request(manager, &fixture.workspace).await.unwrap();
    (manager
        .reviews
        .cancel(manager.as_ref(), None, Some(first.id), None))
    .await
    .unwrap();
    let reviewer = first.reviewer().unwrap().id.clone();
    let space = manager.spaces.workspace_by_id(&reviewer).await.unwrap();
    // As a creation that waits for a seed build holds it.
    let wanted = Wanted::exclusive(ClaimKind::Creation, [&space.repository.worktree.id]);
    let creation = manager.claims.try_take(wanted).await.unwrap().unwrap();

    commit(&fixture.workspace, "two");
    let second = request(manager, &fixture.workspace).await.unwrap();
    assert_eq!(second.state, crate::reviews::ReviewState::Pending);
    assert_ne!(second.reviewer().unwrap().id, reviewer);
    creation.release().await.unwrap();
}

#[tokio::test]
async fn a_reviewers_findings_reach_the_workspace_and_a_later_request_wakes_it() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let first = request(manager, &fixture.workspace).await.unwrap();
    let reviewer = first.reviewer().unwrap().id.clone();
    let space = prepared(manager, &reviewer).await;
    write_review(manager, &space).await;
    let finished = manager
        .reviews
        .review(manager.as_ref(), first.id)
        .await
        .unwrap();
    assert_eq!(finished.status(), "finished: 1 nit");
    let finding = &finished.threads[0];
    // The workspace holds the finding, numbered in it, and settles it.
    assert_eq!(finding.space_id, fixture.workspace.id);
    assert_eq!(finding.opener_id(), Some(&reviewer));
    assert!(finding.finding.is_some_and(|finding| finding.reviewer));

    let head = commit(&fixture.workspace, "two");
    let second = request(manager, &fixture.workspace).await.unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(second.reviewer().unwrap().id, reviewer);
    let moved = manager.spaces.workspace_by_id(&reviewer).await.unwrap();
    let moved_head = shoal_core::test_support::git(&moved.path, &["rev-parse", "HEAD"]);
    assert_eq!(moved_head.trim(), head);
    let unread = manager.agents.unread_messages(&reviewer).await.unwrap();
    let told = (unread.alerts.iter()).any(|alert| {
        alert
            .message
            .starts_with(&format!("{}: review", second.selector()))
    });
    assert!(told, "{:?}", unread.alerts);
}

#[tokio::test]
async fn a_request_whose_reviewer_never_started_starts_its_agent_again() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    // The first request's launch never happens, as when it fails.
    let first = asked(manager, &fixture.workspace).await.unwrap();
    assert!(first.start.is_some());
    let again = asked(manager, &fixture.workspace).await.unwrap();
    assert_eq!(again.review.id, first.review.id);
    let reviewer = first.review.reviewer().map(|reviewer| &reviewer.id);
    let restarted = again.start.as_ref().map(|start| &start.space);
    assert_eq!(restarted, reviewer);
}

#[tokio::test]
async fn a_workspace_cancels_its_reviewers_review_without_naming_it() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let review = request(manager, &fixture.workspace).await.unwrap();
    let here = SpaceSelector::id(&fixture.workspace.id);
    let by = Some(fixture.workspace.id.clone());
    let cancelled = (manager
        .reviews
        .cancel(manager.as_ref(), Some(&here), None, by))
    .await
    .unwrap();
    assert_eq!(
        (cancelled.id, cancelled.state),
        (review.id, crate::reviews::ReviewState::Cancelled)
    );
    // Its reviewer takes the next request.
    let next = request(manager, &fixture.workspace).await.unwrap();
    assert_eq!(next.reviewer(), review.reviewer());
}

#[tokio::test]
async fn a_request_that_wakes_a_reviewer_without_an_agent_starts_it() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    // The first request's launch never happens, and its review is cancelled.
    let first = asked(manager, &fixture.workspace).await.unwrap();
    (manager
        .reviews
        .cancel(manager.as_ref(), None, Some(first.review.id), None))
    .await
    .unwrap();
    let woken = asked(manager, &fixture.workspace).await.unwrap();
    assert_ne!(woken.review.id, first.review.id);
    let reviewer = first.review.reviewer().map(|reviewer| &reviewer.id);
    let started = woken.start.as_ref().map(|start| &start.space);
    assert_eq!(started, reviewer);
}

/// The unresolved findings the view shows of the latest review of the
/// workspace `id`.
async fn viewed_unresolved(manager: &Manager, id: &SpaceId) -> Option<usize> {
    use shoal_protocol::subscriptions::records::Record;
    let current = manager.view.current().await.unwrap();
    (current.records.members()).find_map(|member| match &member.record {
        Record::Space(record) if &record.space.id == id => {
            let worktree = record.space.worktree()?;
            Some(worktree.latest_review.as_ref()?.unresolved)
        }
        _ => None,
    })
}

/// A reviewer's bare thread number counts in its own sequence, as any
/// post's does, though the reviewed workspace gives another thread that
/// number.
#[tokio::test]
async fn a_reviewer_reopens_a_finding_by_its_own_number() {
    use shoal_protocol::threads::{NewPost, OutcomeKind, Resolving, ThreadNumber};
    let fixture = fixture().await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    crate::daemon::test_support::ask(manager, &workspace.id, "Which cache?").await;
    commit(workspace, "one");
    let first = request(manager, workspace).await.unwrap();
    let reviewer = first.reviewer().unwrap().id.clone();
    let reviewer = prepared(manager, &reviewer).await;
    write_review(manager, &reviewer).await;
    let finished = manager.reviews.review(manager.as_ref(), first.id).await;
    let finding = finished.unwrap().threads.remove(0);
    let own = finding.number_of(&reviewer.id).unwrap();
    assert_ne!(own.item, finding.canonical().item);
    let in_space = |id: &SpaceId| crate::daemon::test_support::caller_in(&SpaceSelector::id(id));
    let fixed = Resolving {
        outcome: Some(OutcomeKind::Fixed),
        ..Resolving::default()
    };
    (manager.coordination)
        .resolve_thread(
            &**manager,
            &in_space(&workspace.id),
            ThreadNumber::Full(finding.canonical()),
            fixed,
        )
        .await
        .unwrap();
    commit(workspace, "two");
    let second = request(manager, workspace).await.unwrap();
    assert_eq!(second.reviewer().map(|space| &space.id), Some(&reviewer.id));
    let post = NewPost {
        text: "Still unclear.".into(),
        ..NewPost::default()
    };
    let reopened = (manager.reviews)
        .reopen_finding(
            manager.as_ref(),
            second.id,
            ThreadNumber::Own(own.item),
            &post,
        )
        .await
        .unwrap();
    assert_eq!(reopened.map(|thread| thread.id), Some(finding.id));
}

/// A later review counts the finding it reopened, whose roles then both
/// leave the reviewed workspace, until the finding is resolved.
#[tokio::test]
async fn a_reopened_finding_forwarded_away_still_counts_in_the_latest_review() {
    use shoal_protocol::threads::{NewPost, OutcomeKind, Resolving, ThreadNumber};
    let fixture = fixture().await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    commit(workspace, "one");
    let first = request(manager, workspace).await.unwrap();
    let reviewer = first.reviewer().unwrap().id.clone();
    let reviewer = prepared(manager, &reviewer).await;
    write_review(manager, &reviewer).await;
    let finished = manager.reviews.review(manager.as_ref(), first.id).await;
    let finding = ThreadNumber::Full(finished.unwrap().threads[0].number);
    let in_space = |id: &SpaceId| crate::daemon::test_support::caller_in(&SpaceSelector::id(id));
    let resolving = |outcome| Resolving {
        outcome: Some(outcome),
        ..Resolving::default()
    };
    (manager.coordination)
        .resolve_thread(
            &**manager,
            &in_space(&workspace.id),
            finding,
            resolving(OutcomeKind::Fixed),
        )
        .await
        .unwrap();
    commit(workspace, "two");
    let second = request(manager, workspace).await.unwrap();
    let post = NewPost {
        text: "Still unclear.".into(),
        ..NewPost::default()
    };
    let reopened = (manager.reviews)
        .reopen_finding(manager.as_ref(), second.id, finding, &post)
        .await
        .unwrap();
    assert!(reopened.is_some());
    (manager.reviews)
        .submit_reviewing(manager.as_ref(), second.id, false, None)
        .await
        .unwrap();
    let helper = (manager.spaces)
        .create_child(
            &**manager,
            &SpaceSelector::id(&workspace.id),
            "helper".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let helper = SpaceSelector::id(&helper.id);
    let mut forwarded = finding;
    for (caller, to) in [(&workspace.id, None), (&reviewer.id, Some(&helper))] {
        let thread = (manager.coordination)
            .forward_thread(
                &**manager,
                &in_space(caller),
                forwarded,
                to,
                None,
                false,
                &WrittenIn::HERE,
            )
            .await
            .unwrap();
        forwarded = ThreadNumber::Full(thread.number);
    }
    assert_eq!(viewed_unresolved(manager, &workspace.id).await, Some(1));

    (manager.coordination)
        .resolve_thread(
            &**manager,
            Caller::root(),
            forwarded,
            resolving(OutcomeKind::Fixed),
        )
        .await
        .unwrap();

    assert_eq!(viewed_unresolved(manager, &workspace.id).await, Some(0));
}

#[tokio::test]
async fn a_workspace_that_becomes_a_chat_cancels_the_pending_reviews_of_its_work() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let review = asked(manager, &fixture.workspace).await.unwrap().review;
    let converted = crate::daemon::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };

    (manager.spaces)
        .convert_worktree_to_chat(
            manager.as_ref(),
            &fixture.workspace.id,
            &converted,
            shoal_daemon_base::stops::HandoverHold::Free,
        )
        .await
        .unwrap();

    let after = manager
        .reviews
        .review(manager.as_ref(), review.id)
        .await
        .unwrap();
    assert_eq!(after.state, crate::reviews::ReviewState::Cancelled);
}

#[tokio::test]
async fn sync_dismisses_reopens_and_posts_in_a_finding_through_coordination() {
    let Fixture {
        _root,
        manager,
        workspace,
    } = fixture().await;
    let [review] = finished_reviews(&manager, &workspace.id, 1, 1, "Cap them.").await[..] else {
        panic!("one review is finished");
    };
    let finding = |manager: Arc<Manager>| async move {
        let read = manager
            .store
            .read(move |db| super::super::threads::findings::of_review(db, review));
        read.await.unwrap().remove(0)
    };
    let threads: &dyn Threads = manager.as_ref();
    let open = finding(manager.clone()).await;
    threads.dismiss(&open, "ann".into()).await.unwrap();
    let dismissed = finding(manager.clone()).await;
    let outcome = dismissed
        .resolution
        .as_ref()
        .map(|resolution| resolution.outcome.clone());
    let login = "ann".to_owned();
    assert_eq!(
        outcome,
        Some(shoal_protocol::threads::Outcome::Dismissed { login })
    );
    assert!(
        threads
            .post_for_user(&dismissed, "Late.".into())
            .await
            .is_err()
    );

    threads.reopen(&dismissed).await.unwrap();
    let reopened = finding(manager.clone()).await;
    assert!(reopened.is_open(), "{:?}", reopened.resolution);
    let text = "**ann** on the forge:\n\nStill in [[s99]].".to_owned();
    let posted = threads.post_for_user(&reopened, text.clone());
    let posted = posted.await.unwrap();
    let last = posted
        .posts
        .last()
        .map(|post| (post.sender, post.post.text.clone()));
    assert_eq!(last, Some((shoal_protocol::threads::Sender::User, text)));
}

#[tokio::test]
async fn a_message_to_a_set_that_names_a_reviewer_steers_its_review() {
    use crate::protocol::{AlertMethod, AlertTarget};
    use shoal_protocol::config::modes::ModeName;
    use shoal_protocol::reviews::InfluenceKind;

    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let workspace = SpaceSelector::id(&fixture.workspace.id);
    let caller = crate::daemon::test_support::caller_in(&workspace);
    let launch = Launch {
        agent: Some("fake".into()),
        mode: Some(ModeName::REVIEW),
        ..Launch::default()
    };
    manager
        .spaces
        .launch(&manager.daemon(), launch, LaunchSource::Manual, &caller)
        .await
        .unwrap();
    let latest = || manager.reviews.latest(&**manager, &workspace);
    let review = latest().await.unwrap();
    assert!(review.influences.is_empty(), "{:?}", review.influences);
    let reviewer = review.reviewer().unwrap().id.clone();

    let request = || AlertMethod::SendAlert {
        to: AlertTarget::Spaces {
            spaces: vec![SpaceSelector::id(&reviewer)],
        },
        from: None,
        written_in: WrittenIn::HERE,
        message: "Look at the migration".into(),
        attachments: Vec::new(),
        wake: false,
    };
    let server = crate::daemon::tests::server(manager.clone());
    // A space beside the reviewer's is refused, which influences nothing.
    let beside = manager
        .create_workspace(
            fixture.workspace.repository_id(),
            "beside".into(),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    let beside = crate::daemon::test_support::caller_in(&SpaceSelector::id(&beside.id));
    (crate::daemon::requests::handle(&server, request().into(), &beside, None))
        .await
        .unwrap();
    let review = latest().await.unwrap();
    assert!(review.influences.is_empty(), "{:?}", review.influences);
    (crate::daemon::requests::handle(&server, request().into(), &caller, None))
        .await
        .unwrap();

    let review = latest().await.unwrap();
    let kinds: Vec<_> = review
        .influences
        .iter()
        .map(|influence| influence.kind)
        .collect();
    assert_eq!(kinds, [InfluenceKind::Message]);
}

/// Claude Code and Codex in one tier, each played by a command every
/// machine has. The host's disk and memory must not hold a launch back.
const EQUALS: &str = "[machine.overload.disk]\nenabled = false\n\
     [machine.overload.memory]\nenabled = false\n[agents]\nranking = [['claude', 'codex']]\n\
     [agents.profiles.claude]\ncommand = ['true']\n\
     [agents.profiles.codex]\ncommand = ['true']\n";

/// Request a review of `workspace`'s work, whose author is `author`, without
/// naming a reviewer, and start its agent.
async fn reviewed_after(manager: &Arc<Manager>, workspace: &Workspace, author: &str) -> Review {
    reviewed_with(manager, workspace, author, |_| ()).await
}

/// [`reviewed_after`], with what `ask` adds to the request.
async fn reviewed_with(
    manager: &Arc<Manager>,
    workspace: &Workspace,
    author: &str,
    ask: impl FnOnce(&mut shoal_protocol::reviews::ReviewRequest),
) -> Review {
    use crate::daemon::test_support::{configure, save_last_session_of};
    configure(manager, EQUALS).await;
    save_last_session_of(manager, &workspace.id, author).await;
    commit(workspace, "one");
    let requested = requested_with(manager, workspace, ask).await.unwrap();
    super::start_reviewer(manager, requested.start.unwrap())
        .await
        .unwrap();
    requested.review
}

/// The queue entry of the reviewer of `review`, once a pass chose its
/// profile.
async fn queued_reviewer(manager: &Arc<Manager>, review: &Review) -> crate::model::QueueEntry {
    manager.agents.dispatch_queue(&**manager).await.unwrap();
    let reviewer = review.reviewer().unwrap().id.clone();
    let entries = manager.agents.queue_entries(&**manager).await.unwrap();
    (entries.into_iter())
        .find(|entry| entry.space() == Some(&reviewer))
        .unwrap()
}

/// The agent `review` names as its reviewer's.
async fn named_reviewer(manager: &Manager, review: &Review) -> String {
    let review = manager.reviews.review(manager, review.id).await.unwrap();
    match review.author {
        crate::reviews::Author::Reviewer { agent, .. } => agent.name().to_owned(),
        author => panic!("{author:?}"),
    }
}

#[tokio::test]
async fn each_of_two_equal_agents_reviews_the_others_work() {
    for (author, reviewer) in [("claude", "codex"), ("codex", "claude")] {
        let fixture = fixture().await;
        let manager = &fixture.manager;
        let review = reviewed_after(manager, &fixture.workspace, author).await;
        let queued = queued_reviewer(manager, &review).await;
        assert_eq!(queued.agent.name(), reviewer);
        assert_eq!(named_reviewer(manager, &review).await, reviewer);
    }
}

#[tokio::test]
async fn a_request_that_names_a_model_takes_the_same_reviewer_whoever_the_author_is() {
    for author in ["claude", "codex"] {
        let fixture = fixture().await;
        let manager = &fixture.manager;
        let review = reviewed_with(manager, &fixture.workspace, author, |request| {
            request.model.model = Some("opus".into());
        });
        let queued = queued_reviewer(manager, &review.await).await;
        assert_eq!(queued.agent.name(), "claude");
    }
}

#[tokio::test]
async fn a_review_mode_start_chooses_the_reviewer_from_the_tiers_it_gives() {
    use crate::daemon::test_support::{caller_in, configure, save_last_session_of};
    let fixture = fixture().await;
    let manager = &fixture.manager;
    configure(manager, EQUALS).await;
    save_last_session_of(manager, &fixture.workspace.id, "claude").await;
    commit(&fixture.workspace, "one");
    let workspace = SpaceSelector::id(&fixture.workspace.id);
    let launch: Launch = serde_json::from_value(serde_json::json!({
        "mode": "review",
        "agent_settings": {"tiers": ["claude"]},
    }))
    .unwrap();
    let caller = caller_in(&workspace);
    let daemon = manager.daemon();
    let launched = (manager.spaces).launch(&daemon, launch, LaunchSource::Manual, &caller);
    launched.await.unwrap();
    let review = manager.reviews.latest(&**manager, &workspace);
    let queued = queued_reviewer(manager, &review.await.unwrap()).await;
    assert_eq!(queued.agent.name(), "claude");
}

/// Fail a launch of `agent` in a workspace beside `workspace`, which makes
/// the agent unavailable.
async fn fail_launch_of(manager: &Arc<Manager>, workspace: &Workspace, agent: &str) {
    use crate::daemon::agent_service::tests::queue::queued_in;
    let repository = workspace.repository_id();
    let beside = manager.create_workspace(repository, "beside".into(), None, None, None);
    let beside = beside.await.unwrap();
    let launch = shoal_protocol::protocol::operations::QueuedLaunch::new(agent.into());
    let queued = (manager.agents).queue_add(&**manager, queued_in(&beside, launch));
    let entry = queued.await.unwrap().entry.unwrap();
    (manager.agents)
        .fail_queue_entry(&**manager, &entry.id, "no login")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_review_falls_back_to_the_authors_family_and_names_who_writes_it() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    crate::daemon::test_support::configure(manager, EQUALS).await;
    fail_launch_of(manager, &fixture.workspace, "codex").await;
    let review = reviewed_after(manager, &fixture.workspace, "claude").await;
    let queued = queued_reviewer(manager, &review).await;
    assert_eq!(queued.agent.name(), "claude");
    assert_eq!(named_reviewer(manager, &review).await, "claude");
}

#[tokio::test]
async fn a_woken_reviewer_keeps_its_profile_once_the_author_switched_into_its_family() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    let review = reviewed_after(manager, &fixture.workspace, "claude").await;
    let reviewer = review.reviewer().unwrap().id.clone();
    let space = prepared(manager, &reviewer).await;
    write_review(manager, &space).await;
    assert_eq!(named_reviewer(manager, &review).await, "codex");

    crate::daemon::test_support::save_last_session_of(manager, &fixture.workspace.id, "codex")
        .await;
    commit(&fixture.workspace, "two");
    let second = asked_of(manager, &fixture.workspace, None).await.unwrap();
    assert_eq!(second.review.reviewer(), review.reviewer());
    assert!(second.start.is_none());
    assert_eq!(named_reviewer(manager, &second.review).await, "codex");
}
