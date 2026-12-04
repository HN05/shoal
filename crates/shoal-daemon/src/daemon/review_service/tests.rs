use crate::daemon::scope::Access;
use crate::shoal_dirs::{Contents, ShoalDir};
use crate::time::UnixTime;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use std::sync::Arc;

use super::*;
use crate::model::Workspace;
use crate::{
    daemon::test_support::{configure, install_test_script, manager, repository, until_tests_end},
    reviews::{FailureReason, Review, ReviewId, ReviewState, ReviewTarget},
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_reviews::store;
use shoal_store::transitions::Transition;

/// What `{write}` runs: it says the reviewer started, once its run's
/// checkout exists, then waits until the test wrote its review and says
/// so, or the tests end.
const WRITES: &str = r#"dir="$(dirname '{review}')"
touch "$dir/started"
i=0; while [ ! -e "$dir/written" ] && [ $i -lt 6000 ] && kill -0 {tests} 2>/dev/null; do sleep 0.1; i=$((i+1)); done"#;

struct Fixture {
    root: tempfile::TempDir,
    manager: Arc<Manager>,
    workspace: Workspace,
    /// The repository's directory of review runs.
    runs: ShoalDir,
}

/// A workspace whose reviewers are `[agents.<name>]` scripts, in which
/// `{review}` names a file in the directory they write to, and `{write}`
/// waits until the test has written the review, as [`Fixture::review`]
/// does, with the review scheduler and the agent queue, under a fixed agent
/// limit, running when there are any.
async fn fixture(reviewers: &[(&str, &str)], review: &str) -> Fixture {
    fixture_with(reviewers, review, "").await
}

/// [`fixture`] with `settings` in each reviewer's table.
async fn fixture_with(reviewers: &[(&str, &str)], review: &str, settings: &str) -> Fixture {
    let (root, manager) = manager().await;
    let result = root.path().join("review.json");
    let mut config = format!("[review]\n{review}\n");
    for (name, script) in reviewers {
        let path = root.path().join(format!("{name}.sh"));
        let script = script.replace("{write}", WRITES);
        let script = script.replace("{review}", &result.to_string_lossy());
        let script = script.replace("{tests}", &std::process::id().to_string());
        install_test_script(&path, format!("#!/bin/sh\n{script}\n"));
        config.push_str(&format!(
            "[agents.{name}]\ncommand = ['{}']\nreview = ['{{prompt}}']\n\
             gate = ['{{prompt}}', '{{schema}}']\n{settings}",
            path.display()
        ));
    }
    config.push_str("[machine]\nmax_heavy_agents = 4\n[machine.overload.disk]\nenabled = false\n");
    configure(&manager, &config).await;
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
    if !reviewers.is_empty() {
        tokio::spawn(shoal_reviews::run(manager.reviews.clone(), manager.clone()));
        tokio::spawn(crate::daemon::queued_starts::run(
            manager.agents.clone(),
            manager.clone(),
        ));
    }
    Fixture {
        root,
        manager,
        workspace,
        runs: ShoalDir::of(&repo, Contents::ReviewRuns),
    }
}

impl Fixture {
    /// The directory of the runs of the workspace's reviews.
    fn run(&self) -> std::path::PathBuf {
        self.runs.root().join(self.workspace.id.as_str())
    }

    /// The workspace's run, as review `id` left it, without a checkout.
    fn left_run(&self, id: ReviewId) -> std::path::PathBuf {
        self.runs.create().unwrap();
        let run = self.run();
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("review"), id.to_string()).unwrap();
        run
    }

    /// A review of the workspace, once its run ended and delivered it.
    async fn review(&self) -> Review {
        self.review_of(&self.workspace.id).await
    }

    async fn review_of(&self, workspace: &SpaceId) -> Review {
        self.review_by(workspace, None).await
    }

    /// [`Self::review_of`] by `agent`, else the configured reviewer.
    async fn review_by(&self, workspace: &SpaceId, agent: Option<&str>) -> Review {
        let mut ended = self.manager.reviews.ends();
        let queued = self
            .manager
            .reviews
            .queue(
                self.manager.as_ref(),
                &SpaceSelector::id(workspace),
                ReviewTarget::Workspace,
                agent.map(crate::agent::Agent::from),
                Default::default(),
            )
            .await
            .unwrap();
        self.write_until_ended(&mut ended).await;
        self.manager
            .reviews
            .wait(self.manager.as_ref(), queued.id)
            .await
            .unwrap()
    }

    /// Write the review of each reviewer that waits for it, until a run
    /// ends.
    async fn write_until_ended(&self, ended: &mut tokio::sync::watch::Receiver<u64>) {
        let started = self.root.path().join("started");
        loop {
            tokio::select! {
                changed = ended.changed() => {
                    changed.unwrap();
                    break;
                }
                () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
            }
            if std::fs::remove_file(&started).is_ok() {
                self.write_running().await;
            }
        }
        let _ = std::fs::remove_file(self.root.path().join("written"));
    }

    /// Write the running review through the requests its reviewer's
    /// `shoal` commands send under its run's scope: one should-fix finding
    /// on `tracked`, then the submit; and tell the reviewer it may exit.
    async fn write_running(&self) {
        use crate::protocol::{ReviewMethod, ThreadMethod};
        use shoal_protocol::code::{Lines, NewCodeRef};
        use shoal_protocol::threads::ThreadOpening;
        let manager = &self.manager;
        let running = (manager.store).read(store::running).await.unwrap();
        let id = running[0];
        let workspace = manager.reviews.workspace_of(id).await.unwrap();
        let checkout = self.runs.root().join(workspace.as_str()).join("checkout");
        let caller = crate::daemon::scope::Caller {
            access: Access::Review(id),
            ..crate::daemon::scope::Caller::of_space(workspace)
        };
        let opening = ThreadOpening {
            body: Some("Name it.".into()),
            code: vec![NewCodeRef {
                path: checkout.join("tracked"),
                lines: Some(Lines { start: 0, end: 1 }),
                contents: None,
            }],
            severity: Some(crate::reviews::Severity::ShouldFix),
            ..ThreadOpening::named("Unclear")
        };
        let requests = [
            ThreadMethod::OpenThread {
                opening,
                kind: None,
                to: None,
                from: None,
            }
            .into(),
            ReviewMethod::SubmitReview {
                workspace: None,
                approve: false,
                summary: Some("One problem.".into()),
            }
            .into(),
        ];
        let server = crate::daemon::tests::server(manager.clone());
        for request in requests {
            (crate::daemon::requests::handle(&server, request, &caller, None))
                .await
                .unwrap();
        }
        std::fs::write(self.root.path().join("written"), "").unwrap();
    }
}

#[tokio::test]
async fn a_review_protection_stops_is_queued_again() {
    let fixture = fixture(&[("slow", &until_tests_end())], "agent = 'slow'").await;
    let manager = &fixture.manager;
    let queued = manager
        .reviews
        .queue(
            manager.as_ref(),
            &SpaceSelector::id(&fixture.workspace.id),
            ReviewTarget::Workspace,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let mut changed = manager.store.watch_changes();
    while manager
        .reviews
        .review(manager.as_ref(), queued.id)
        .await
        .unwrap()
        .state
        != ReviewState::Running
    {
        changed.changed().await.unwrap();
    }
    assert!(
        manager
            .agents
            .stop_for_overload(&**manager, crate::daemon::overload::Pressure::Memory)
            .await
    );
    while manager
        .reviews
        .review(manager.as_ref(), queued.id)
        .await
        .unwrap()
        .state
        != ReviewState::Queued
    {
        changed.changed().await.unwrap();
    }
    let review = manager
        .reviews
        .review(manager.as_ref(), queued.id)
        .await
        .unwrap();
    assert_eq!((review.head, review.started_at), (None, None));
    // A restarted daemon keeps it waiting for healthy readings.
    let id = queued.id;
    assert!(
        manager
            .store
            .write(move |db| store::waits_for_recovery(db, id))
            .await
            .unwrap()
    );
    // It waits for healthy readings; a cancel still ends it.
    let mut ended = manager.reviews.ends();
    let cancelled = manager
        .reviews
        .cancel(manager.as_ref(), None, Some(queued.id), None)
        .await
        .unwrap();
    assert_eq!(cancelled.state, ReviewState::Cancelled);
    ended.changed().await.unwrap();
}

#[tokio::test]
async fn a_replaced_checkout_is_not_reviewed() {
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let repository = fixture
        .manager
        .repositories
        .repository(fixture.workspace.repository_id())
        .await
        .unwrap();
    // Another worktree on the same branch at the workspace's path.
    let path = fixture.workspace.path.to_str().unwrap();
    crate::daemon::test_support::git(&repository.path, &["worktree", "remove", "--force", path]);
    crate::daemon::test_support::git(
        &repository.path,
        &[
            "worktree",
            "add",
            "-q",
            path,
            fixture.workspace.branch().map(BranchName::as_str).unwrap(),
        ],
    );
    let review = fixture.review().await;
    assert_eq!(review.state, ReviewState::Failed, "{review:?}");
    assert_eq!(review.failure, Some(FailureReason::ExecutionFailed));
    assert_eq!(review.reviewer, None);
}

#[tokio::test]
async fn removing_the_workspace_stops_its_review() {
    let fixture = fixture(&[("slow", &until_tests_end())], "agent = 'slow'").await;
    let manager = &fixture.manager;
    let queued = manager
        .reviews
        .queue(
            manager.as_ref(),
            &SpaceSelector::id(&fixture.workspace.id),
            ReviewTarget::Workspace,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let mut changed = manager.store.watch_changes();
    while manager
        .reviews
        .review(manager.as_ref(), queued.id)
        .await
        .unwrap()
        .state
        != ReviewState::Running
    {
        changed.changed().await.unwrap();
    }
    let mut ended = manager.reviews.ends();
    manager
        .spaces
        .remove_selected(
            &**manager,
            &SpaceSelector::id(&fixture.workspace.id),
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    ended.changed().await.unwrap();
    assert!(
        manager
            .reviews
            .review(manager.as_ref(), queued.id)
            .await
            .is_err()
    );
    assert!(!fixture.run().exists());
}

#[tokio::test]
async fn the_coordinating_agent_hears_one_line() {
    use crate::state::AgentState;
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let manager = &fixture.manager;
    let parent = &fixture.workspace;
    let child = manager
        .spaces
        .create_child(
            &**manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for workspace in [&parent.id, &child.id] {
        manager
            .agents
            .set_agent_state(
                &**manager,
                &SpaceSelector::from(workspace.as_str()),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    fixture.review_of(&child.id).await;
    let received: Vec<String> = manager
        .agents
        .agent_messages(&**manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap()
        .into_iter()
        .map(|message| message.text())
        .collect();
    let [line] = received.as_slice() else {
        panic!("{received:?}");
    };
    let prefix = format!("{} child: ", child.number);
    assert!(line.starts_with(&prefix), "{line}");
}

#[tokio::test]
async fn workspace_processes_act_on_the_reviews_of_their_tree_only() {
    use crate::{
        daemon::scope::{Caller, ScopedExecution, authorize},
        protocol::ReviewMethod,
    };
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let manager = &fixture.manager;
    let parent = &fixture.workspace;
    let child = manager
        .spaces
        .create_child(
            &**manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let parent_review = fixture.review().await;
    let child_review = fixture.review_of(&child.id).await;
    manager
        .agents
        .executions()
        .issue_scope(
            "scope".into(),
            Caller {
                space_id: parent.id.clone(),
                execution: Some(ScopedExecution {
                    id: "execution".into(),
                    kind: crate::daemon::executions::ExecutionKind::Command,
                    agent_execution: None,
                }),
                granted: None,
                access: Access::Full,
                vouched: None,
            },
        )
        .await;
    let cancel = |review: &Review| ReviewMethod::CancelReview {
        workspace: None,
        id: Some(review.id),
        here: false,
    };
    // The parent's agent reaches its own and its child's reviews.
    for review in [&parent_review, &child_review] {
        authorize(manager, Some(&"scope".into()), &mut cancel(review))
            .await
            .unwrap();
    }
    manager
        .agents
        .executions()
        .issue_scope(
            "child-scope".into(),
            Caller {
                space_id: child.id.clone(),
                execution: None,
                granted: None,
                access: Access::Full,
                vouched: None,
            },
        )
        .await;
    assert!(
        authorize(
            manager,
            Some(&"child-scope".into()),
            &mut cancel(&parent_review)
        )
        .await
        .is_err()
    );
    let mut show = ReviewMethod::ShowReview {
        workspace: None,
        id: Some(parent_review.id),
    };
    assert!(
        authorize(manager, Some(&"child-scope".into()), &mut show)
            .await
            .is_err()
    );
    let mut own = ReviewMethod::ShowReview {
        workspace: None,
        id: None,
    };
    authorize(manager, Some(&"child-scope".into()), &mut own)
        .await
        .unwrap();
    assert!(
        matches!(own, ReviewMethod::ShowReview { workspace: Some(id), .. } if id == SpaceSelector::id(&child.id))
    );
}

/// A review run's scope reads threads as its workspace's does, and writes
/// only its review.
#[tokio::test]
async fn a_review_run_reads_threads() {
    use crate::protocol::ThreadMethod;
    use shoal_protocol::threads::{ThreadNumber, ThreadState};
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    let review = fixture.review().await;
    let caller = crate::daemon::scope::Caller {
        access: Access::Review(review.id),
        ..crate::daemon::scope::Caller::of_space(workspace.id.clone())
    };
    let server = crate::daemon::tests::server(manager.clone());
    let reads = [
        ThreadMethod::ShowThread {
            thread: ThreadNumber::Full(review.threads[0].number),
        },
        ThreadMethod::ListThreads {
            space: Some(SpaceSelector::id(&workspace.id)),
            state: ThreadState::All,
            for_user: false,
        },
    ];
    for read in reads {
        let answered = crate::daemon::requests::handle(&server, read.into(), &caller, None);
        answered.await.unwrap();
    }
}

#[tokio::test]
async fn a_finding_is_a_thread_its_workspace_resolves_keeping_its_false_positive() {
    use shoal_protocol::threads::{
        OutcomeKind, Resolving, Sender, ThreadKind, ThreadNumber, ThreadStatus,
    };
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    let review = fixture.review().await;
    let [thread] = review.threads.as_slice() else {
        panic!("{:?}", review.threads);
    };
    assert_eq!(
        (thread.kind, thread.opener),
        (ThreadKind::Review, Sender::Shoal)
    );
    assert_eq!(thread.status(), ThreadStatus::Queued);
    assert_eq!(thread.about().unwrap().original.to_string(), "tracked:1");
    let agent = crate::daemon::scope::Caller {
        space_id: workspace.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    let resolving = Resolving {
        outcome: Some(OutcomeKind::FalsePositive),
        reason: Some("The type names it.".into()),
        ..Resolving::default()
    };
    let number = ThreadNumber::Full(thread.number);
    (manager
        .coordination
        .resolve_thread(&**manager, &agent, number, resolving))
    .await
    .unwrap();
    let path = (manager
        .repositories
        .false_positives_path(workspace.repository_id()))
    .await
    .unwrap()
    .unwrap();
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.contains("The type names it."), "{kept}");
    // It names the finding by its review and its place there.
    let finding = format!("finding = \"{}.1\"", review.id);
    assert!(kept.contains(&finding), "{kept}");
    let shown = (manager.reviews.review(manager.as_ref(), review.id))
        .await
        .unwrap();
    assert_eq!(shown.unresolved().count(), 0);

    // Reopening it drops it from the false positives.
    (manager
        .coordination
        .resolve_thread(&**manager, &agent, number, Resolving::default()))
    .await
    .unwrap();
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(!kept.contains("The type names it."), "{kept}");
}

/// A reviewer that, asked to answer, exits at once while `silent` exists,
/// and otherwise writes its scope token to `token` and waits until the
/// test answered for it; asked to review, it waits for the test's review.
const ANSWERS: &str = r#"dir="$(dirname '{review}')"
case "$1" in *'post your reply once'*)
[ -e "$dir/silent" ] && exit 0
printf '%s' "$SHOAL_SCOPE_TOKEN" > "$dir/token.tmp" && mv "$dir/token.tmp" "$dir/token"
i=0; while [ ! -e "$dir/answered" ] && [ $i -lt 6000 ] && kill -0 {tests} 2>/dev/null; do sleep 0.1; i=$((i+1)); done;;
*) {write};; esac"#;

#[tokio::test]
async fn the_reviewer_answers_its_workspace_s_post_in_a_finding_s_thread_with_shoal_send() {
    use crate::protocol::{Operation, ThreadMethod};
    use shoal_protocol::scope_tokens::ScopeToken;
    use shoal_protocol::threads::{NewPost, Sender, Side, ThreadNumber};
    let fixture = fixture(&[("fake", ANSWERS)], "agent = 'fake'").await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    let review = fixture.review().await;
    let (id, number) = (
        review.threads[0].id,
        ThreadNumber::Full(review.threads[0].number),
    );
    let post = |text: &str| NewPost {
        text: text.into(),
        ..NewPost::default()
    };
    let holder = crate::daemon::scope::Caller::of_space(workspace.id.clone());
    let send_as_holder = |text| {
        manager.coordination.post_to_thread(
            &**manager,
            &holder,
            number,
            post(text),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    };
    let posts = |count| async move {
        let mut changed = manager.store.watch_changes();
        loop {
            let thread = manager
                .coordination
                .thread(&**manager, Caller::root(), number);
            let thread = thread.await.unwrap();
            if thread.posts.len() >= count {
                return thread.posts;
            }
            changed.changed().await.unwrap();
        }
    };

    // A run that exits without posting leaves Shoal to say so.
    let dir = fixture.root.path();
    std::fs::write(dir.join("silent"), "").unwrap();
    send_as_holder("Is this reachable?").await.unwrap();
    let why = posts(3).await.pop().unwrap();
    assert_eq!((why.side, why.sender), (Some(Side::Opener), Sender::Shoal));
    assert!(
        why.post.text.contains("without answering"),
        "{}",
        why.post.text
    );

    // Another posts its answer under its own scope, which ends with it.
    std::fs::remove_file(dir.join("silent")).unwrap();
    send_as_holder("Even from parse?").await.unwrap();
    let token = loop {
        match std::fs::read_to_string(dir.join("token")) {
            Ok(token) => break ScopeToken::from(token),
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
        }
    };
    let mut answer: Operation = ThreadMethod::Post {
        thread: number,
        post: post("It is reachable from parse."),
        attachments: Vec::new(),
        code: Vec::new(),
        edits: Vec::new(),
        from: None,
    }
    .into();
    let caller = crate::daemon::scope::authorize(manager, Some(&token), &mut answer);
    let caller = caller.await.unwrap();
    assert_eq!(caller.access, Access::Answer(id));
    let mut ended = manager.reviews.ends();
    let server = crate::daemon::tests::server(manager.clone());
    (crate::daemon::requests::handle(&server, answer, &caller, None))
        .await
        .unwrap();
    std::fs::write(dir.join("answered"), "").unwrap();
    ended.changed().await.unwrap();
    assert!(manager.operations.caller(&token).is_none());
    let posts = posts(5).await;
    assert_eq!(posts.len(), 5);
    let texts: Vec<_> = (posts.iter())
        .map(|post| (post.sender, post.post.text.as_str()))
        .collect();
    assert_eq!(
        texts[3..],
        [
            (Sender::Space, "Even from parse?"),
            (Sender::Shoal, "It is reachable from parse.")
        ]
    );
}

#[tokio::test]
async fn a_later_review_reopens_only_a_fixed_finding_of_its_workspace() {
    use shoal_protocol::threads::{Outcome, OutcomeKind, Resolving, ThreadNumber};
    let fixture = fixture(&[("fake", "{write}")], "agent = 'fake'").await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    let review = fixture.review().await;
    let (number, id) = (review.threads[0].number, review.threads[0].id);
    let reopen = |why: &'static str| {
        let workspace = workspace.id.clone();
        manager.store.write(move |tx| {
            let fixed = crate::daemon::threads::findings::fixed_finding(tx, &workspace, number)?;
            assert_eq!(
                fixed.is_some(),
                crate::daemon::threads::findings::reopen(tx, &workspace, id, why)?
            );
            Ok(fixed.is_some())
        })
    };
    assert!(!reopen("Still.").await.unwrap());
    let fixed = Resolving {
        outcome: Some(OutcomeKind::Fixed),
        ..Resolving::default()
    };
    (manager.coordination.resolve_thread(
        &**manager,
        Caller::root(),
        ThreadNumber::Full(number),
        fixed,
    ))
    .await
    .unwrap();
    assert!(reopen("The empty case still panics.").await.unwrap());
    let thread =
        (manager
            .coordination
            .thread(&**manager, Caller::root(), ThreadNumber::Full(number)))
        .await
        .unwrap();
    assert!(thread.is_open());
    let last = thread.last_post().unwrap();
    assert!(
        last.post.text.ends_with("The empty case still panics."),
        "{}",
        last.post.text
    );
    // A thread of another kind, or resolved otherwise, stays as it is.
    let wont = Resolving {
        outcome: Some(OutcomeKind::WontFix),
        reason: Some("Rare.".into()),
        ..Resolving::default()
    };
    (manager.coordination.resolve_thread(
        &**manager,
        Caller::root(),
        ThreadNumber::Full(number),
        wont,
    ))
    .await
    .unwrap();
    assert!(!reopen("Still.").await.unwrap());
    let thread =
        (manager
            .coordination
            .thread(&**manager, Caller::root(), ThreadNumber::Full(number)))
        .await
        .unwrap();
    assert!(matches!(
        thread.resolution.map(|resolution| resolution.outcome),
        Some(Outcome::WontFix { .. })
    ));
}

#[tokio::test]
async fn all_holds_the_users_own_commands_too() {
    use shoal_reviews::required::Gate;
    let fixture = fixture(&[], "require_for_pr = 'all'").await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspace);
    let head = shoal_daemon_base::workspace_heads::current_head(workspace)
        .await
        .unwrap();
    let refused = manager
        .reviews
        .require(manager.as_ref(), workspace, Gate::Pr, &head, Caller::root())
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains(head.short()), "{refused}");
    // require_for_ready stays off.
    let selector = SpaceSelector::id(&workspace.id);
    (manager
        .spaces
        .mark_ready(&**manager, &selector, Default::default(), Caller::root()))
    .await
    .unwrap();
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
                let review = store::queue(
                    tx,
                    &id,
                    &ReviewTarget::Workspace,
                    &"absent".into(),
                    &Default::default(),
                    UnixTime::from_seconds(1),
                )?
                .id();
                let started = store::start(
                    tx,
                    review,
                    &"head".into(),
                    &"base".into(),
                    UnixTime::from_seconds(2),
                )?;
                assert_eq!(started, Transition::Moved);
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
                        workspace: &id,
                        severity: shoal_protocol::reviews::Severity::Nit,
                        title: "Long",
                        body: &body,
                        code: std::slice::from_ref(&code),
                    };
                    records.open_finding(tx, &finding)?;
                }
                let now = UnixTime::from_seconds(3);
                let submitted =
                    store::submit_run(tx, &records, review, &id, Some("Long."), false, now)?;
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
    let fixture = fixture(&[], "").await;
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
    let fixture = fixture(&[], "").await;
    let manager = fixture.manager.clone();
    let body = "y".repeat(shoal_protocol::threads::MAX_POST_LEN);
    let id = finished_reviews(&manager, &fixture.workspace.id, 1, 9, &body).await[0];
    let method = serde_json::json!({"show_review": {"id": id}});
    let (frames, json) = serve_pieces(&manager, method).await;
    assert!(frames > 1, "{frames}");
    let review: Review = serde_json::from_str(&json).unwrap();
    assert_eq!(review.threads.len(), 9);
}

#[tokio::test]
async fn removing_the_repository_stops_its_reviews_first() {
    let fixture = fixture(&[("slow", &until_tests_end())], "agent = 'slow'").await;
    let manager = &fixture.manager;
    let queued = manager
        .reviews
        .queue(
            manager.as_ref(),
            &SpaceSelector::id(&fixture.workspace.id),
            ReviewTarget::Workspace,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let mut changed = manager.store.watch_changes();
    while manager
        .reviews
        .review(manager.as_ref(), queued.id)
        .await
        .unwrap()
        .state
        != ReviewState::Running
    {
        changed.changed().await.unwrap();
    }
    manager
        .repositories
        .remove(&**manager, fixture.workspace.repository_id())
        .await
        .unwrap();
    assert!(!fixture.runs.root().exists());
}

#[tokio::test]
async fn a_run_left_in_the_repository_directory_holds_back_its_removal() {
    let fixture = fixture(&[], "").await;
    let manager = &fixture.manager;
    let repository = fixture.workspace.repository_id().clone();
    let run = fixture.left_run(ReviewId(7));
    std::fs::create_dir_all(run.join("checkout")).unwrap();
    assert!(
        manager
            .repositories
            .remove(&**manager, &repository)
            .await
            .is_err()
    );
    assert!(run.exists());
}

#[tokio::test]
async fn a_pr_review_reads_the_head_its_workspace_moved_to_while_it_waited() {
    let (root, manager) = manager().await;
    // Whatever the run does, the review records the commit it read.
    let script = root.path().join("reviewer.sh");
    install_test_script(&script, "#!/bin/sh\ntrue\n");
    configure(
        &manager,
        &format!(
            "[review]\nagent = 'reviewer'\n[agents.reviewer]\ncommand = ['{}']\nreview = ['{{prompt}}']\n\
             [machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n",
            script.display()
        ),
    )
    .await;
    let path = repository(root.path(), "repo");
    crate::daemon::test_support::git(&path, &["update-ref", "refs/remotes/origin/main", "main"]);
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .spaces
        .create_commit_workspace(
            &*manager,
            (&repo.id).into(),
            (None, Caller::root()),
            crate::protocol::CommitStart::Revision(None),
            Default::default(),
        )
        .await
        .unwrap();
    tokio::spawn(shoal_reviews::run(manager.reviews.clone(), manager.clone()));
    tokio::spawn(crate::daemon::queued_starts::run(
        manager.agents.clone(),
        manager.clone(),
    ));
    // No admission pass runs while the test holds the gate, so the review
    // waits for one.
    let gate = manager.agents.claim_admission().await.unwrap();
    let mut ended = manager.reviews.ends();
    let target = ReviewTarget::Pr {
        url: "https://forge.example/team/repo/pulls/8".parse().unwrap(),
        head: "topic".into(),
        base: "main".into(),
        post: false,
    };
    let queued = manager
        .reviews
        .queue(
            manager.as_ref(),
            &SpaceSelector::id(&workspace.id),
            target,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    // The review read the workspace and waits for admission.
    while manager.agents.agent_queue().waiting_oneshots().is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    // Meanwhile the PR's head moves, and its workspace with it.
    std::fs::write(workspace.path.join("moved"), "moved\n").unwrap();
    crate::daemon::test_support::commit(&workspace.path, "moved");
    let moved = crate::daemon::test_support::git(&workspace.path, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let (id, commit) = (workspace.id.clone(), moved.clone());
    manager
        .store
        .write(move |db| {
            db.execute(
                "UPDATE workspaces SET start_commit=?2 WHERE id=?1",
                rusqlite::params![id, commit],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    drop(gate);
    manager.agents.agent_queue().wake();
    ended.changed().await.unwrap();
    let review = manager
        .reviews
        .wait(manager.as_ref(), queued.id)
        .await
        .unwrap();
    assert_eq!(review.head, Some(moved.as_str().into()), "{review:?}");
}
