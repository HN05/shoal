use super::*;
use crate::reviews::{Author, ReviewId, ReviewState};
use crate::time::UnixTime;

fn finding(item: u32, path: &str, severity: Severity) -> Thread {
    crate::stand_in::finding(item, path, severity, "It breaks.")
}

fn first_code(thread: &mut Thread) -> &mut shoal_protocol::code::CodeRef {
    (thread.posts[0].references.iter_mut())
        .find_map(shoal_protocol::references::Reference::code_mut)
        .unwrap()
}

fn review(threads: Vec<Thread>) -> Review {
    Review {
        id: ReviewId(9),
        number: 1,
        workspace_id: "work".into(),
        workspace: "fix-login".into(),
        workspace_number: None,
        target: ReviewTarget::Pr {
            url: "https://forge.example/team/repo/pulls/4".parse().unwrap(),
            head: "fix-login".into(),
            base: "main".into(),
            publish: true,
        },
        author: Author::Reviewer {
            space: shoal_protocol::threads::ThreadSpace::here("reviewer".into()),
            agent: "claude".into(),
        },
        state: ReviewState::Finished,
        head: Some("0123456789abcdef".into()),
        base: Some("base".into()),
        created_at: UnixTime::from_seconds(1),
        ended_at: None,
        summary: Some("One blocker.".into()),
        verdict: Some(crate::reviews::Verdict::RequestChanges),
        threads,
        reopened: Vec::new(),
        published: None,
        influences: Vec::new(),
        outdated: None,
        part: None,
    }
}

#[test]
fn findings_on_diff_lines_become_line_comments_and_the_rest_go_in_the_body() {
    let review = review(vec![
        finding(1, "src/a.rs", Severity::Blocker),
        finding(2, "README.md", Severity::Nit),
    ]);
    let inline = |thread: &Thread| thread.about().unwrap().original.path == "src/a.rs";
    let posted = new_review(&review, inline, None);
    // A verdict of any kind posts as a comment.
    assert_eq!(posted.verdict, ReviewVerdict::Comment);
    assert_eq!(posted.comments.len(), 1);
    assert_eq!(posted.comments[0].path, "src/a.rs");
    assert_eq!(posted.comments[0].line, 7);
    assert!(
        posted.comments[0].body.contains("Problem 1"),
        "{}",
        posted.comments[0].body
    );
    assert!(posted.body.starts_with("One blocker."), "{}", posted.body);
    assert!(posted.body.contains("README.md:7"), "{}", posted.body);
    assert!(!posted.body.contains("Problem 1"), "{}", posted.body);
    assert!(posted.body.contains("1 blocker, 1 nit"), "{}", posted.body);
    assert!(posted.body.ends_with(&format!("_{AUTOMATED_NOTE}_")));
    assert!(!posted.body.contains("0123456789ab"), "{}", posted.body);
    posted.validate().unwrap();
}

#[test]
fn a_review_of_a_moved_head_puts_every_finding_in_the_body() {
    let review = review(vec![finding(1, "src/a.rs", Severity::Blocker)]);
    let posted = new_review(&review, |_| false, Some(&"0123456789abcdef".into()));
    assert!(posted.comments.is_empty());
    assert_eq!(posted.commit, None);
    assert!(posted.body.contains("src/a.rs:7"), "{}", posted.body);
    assert!(posted.body.contains("0123456789ab"), "{}", posted.body);
}

#[test]
fn a_comment_on_another_version_than_the_reviewed_commit_goes_in_the_body() {
    let mut written = finding(1, "src/a.rs", Severity::Blocker);
    first_code(&mut written).commit = Some("fedcba9876543210".into());
    let review = review(vec![written]);
    let posted = new_review(&review, |_| true, None);
    assert!(posted.comments.is_empty());
    assert!(posted.body.contains("src/a.rs:7"), "{}", posted.body);
}

#[test]
fn a_clean_review_posts_its_summary_without_the_note() {
    let posted = new_review(&review(Vec::new()), |_| true, None);
    assert!(posted.body.starts_with("One blocker."), "{}", posted.body);
    assert!(!posted.body.contains(AUTOMATED_NOTE), "{}", posted.body);
    posted.validate().unwrap();
}

#[test]
fn a_review_of_one_commit_names_it_and_comments_on_its_lines() {
    let mut finding = finding(1, "src/a.rs", Severity::Blocker);
    first_code(&mut finding).commit = Some("c1c1c1c1c1c1".into());
    let mut review = review(vec![finding]);
    review.head = Some("c1c1c1c1c1c1".into());
    review.part = Some(crate::reviews::CommitPart {
        series: "0123456789abcdef".into(),
        base: "b0b1b2b".into(),
        lead: ReviewId(9),
        position: 2,
        count: 3,
        subject: "Read the series".to_owned(),
        patch_id: "9f8e7d".to_owned(),
    });
    let posted = new_review(&review, |_| true, None);
    assert_eq!(posted.comments.len(), 1);
    let expected = "Commit c1c1c1c1c1c1 Read the series (2 of 3): One blocker.";
    assert!(posted.body.starts_with(expected), "{}", posted.body);
}

fn linked(urls: &[&str]) -> SpaceLinks {
    let item = |url: &&str| crate::model::LinkedItem {
        url: url.parse().unwrap(),
        title: None,
    };
    SpaceLinks {
        prs: urls.iter().map(item).collect(),
        ..SpaceLinks::default()
    }
}

fn of_workspace(mut review: Review) -> Review {
    review.target = ReviewTarget::Workspace;
    review
}

#[test]
fn a_workspace_review_publishes_to_the_one_pr_its_workspace_links() {
    let review = of_workspace(review(Vec::new()));
    let series = [review.clone()];
    let pull = "https://forge.example/team/repo/pulls/7";
    let publishing = plan(&review, &series, &linked(&[pull])).unwrap();
    assert_eq!(publishing.pull.to_string(), pull);
    assert_eq!(publishing.reviews.len(), 1);

    let none = plan(&review, &series, &SpaceLinks::default()).unwrap_err();
    assert!(format!("{none:#}").contains("shoal pr open"), "{none:#}");
    let several = [pull, "https://forge.example/team/repo/pulls/8"];
    let refused = plan(&review, &series, &linked(&several)).unwrap_err();
    assert!(format!("{refused:#}").contains("pulls/8"), "{refused:#}");
}

#[test]
fn a_pending_cancelled_or_published_review_is_refused_and_a_failed_one_retried() {
    let finished = review(Vec::new());
    let mut pending = finished.clone();
    pending.state = ReviewState::Pending;
    let error = plan(&pending, &[pending.clone()], &SpaceLinks::default()).unwrap_err();
    assert!(error.to_string().contains("still being written"), "{error}");

    let mut cancelled = finished.clone();
    cancelled.state = ReviewState::Cancelled;
    let error = plan(&cancelled, &[cancelled.clone()], &SpaceLinks::default()).unwrap_err();
    assert!(error.to_string().contains("cancelled"), "{error}");

    let mut published = finished.clone();
    let url = "https://forge.example/team/repo/pulls/4".to_owned();
    published.published = Some(Publication::Published { url: url.clone() });
    let error = plan(&published, &[published.clone()], &SpaceLinks::default()).unwrap_err();
    assert!(error.to_string().contains(&url), "{error}");

    let mut failed = finished;
    failed.published = Some(Publication::Failed {
        error: "refused".into(),
    });
    let series = [failed.clone()];
    let publishing = plan(&failed, &series, &SpaceLinks::default()).unwrap();
    assert_eq!(publishing.reviews.len(), 1);
}

#[test]
fn a_series_publishes_its_finished_reviews_not_yet_published_in_order() {
    let lead = review(Vec::new());
    let mut cancelled = lead.clone();
    (cancelled.id, cancelled.state) = (ReviewId(10), ReviewState::Cancelled);
    let mut published = lead.clone();
    published.id = ReviewId(11);
    published.published = Some(Publication::Published {
        url: "https://forge.example/team/repo/pulls/4".into(),
    });
    let mut last = lead.clone();
    last.id = ReviewId(12);
    let series = [lead.clone(), cancelled, published, last];
    let publishing = plan(&series[3], &series, &SpaceLinks::default()).unwrap();
    let ids: Vec<ReviewId> = publishing.reviews.iter().map(|review| review.id).collect();
    assert_eq!(ids, [ReviewId(9), ReviewId(12)]);

    let mut writing = series.to_vec();
    writing[1].state = ReviewState::Pending;
    assert!(plan(&writing[0], &writing, &SpaceLinks::default()).is_err());

    let mut unconfirmed = series.to_vec();
    unconfirmed[2].published = Some(Publication::Sending {
        url: "https://forge.example/team/repo/pulls/4".into(),
    });
    let refused = plan(&unconfirmed[0], &unconfirmed, &SpaceLinks::default()).unwrap_err();
    assert!(
        refused.to_string().contains("may already be on"),
        "{refused}"
    );
}

mod published {
    use super::*;
    use crate::daemon::{FindingCode, FindingThread, ThreadRecords as _};
    use crate::stand_in::{Fixture, forge::PostFailure};
    use crate::store::{Commits, Submitted};
    use shoal_ids::space_ids::SpaceId;
    use shoal_protocol::code::Lines;
    use shoal_store::test_support::seeds;

    const REVIEWER: &str = "reviewer";
    const PULL: &str = "https://forge.example/team/repo/pulls/4";

    /// The fixture, with the reviewer's workspace.
    async fn fixture() -> Fixture {
        let fixture = Fixture::new(tempfile::tempdir().unwrap(), "").await;
        (fixture.reviews.store)
            .write(|tx| {
                let mut reviewer = shoal_protocol::test_support::workspace(
                    REVIEWER,
                    "repo",
                    REVIEWER,
                    "/reviewer".as_ref(),
                );
                reviewer.number = 2.into();
                seeds::workspace(tx, &reviewer)?;
                Ok(())
            })
            .await
            .unwrap();
        fixture
    }

    impl Fixture {
        /// A pending review of the PR at a new commit that makes `login`
        /// hold `text`, with a blocker on its second line, which the
        /// request asked to publish when `publish`.
        async fn reviewed(&self, publish: bool, text: &str) -> (ReviewId, CommitId) {
            let path = &self.workspace.path;
            std::fs::write(path.join("login"), text).unwrap();
            let committed = crate::test_support::git(path, &["hash-object", "login"]);
            (self.reviewed_in(publish, text, Some(committed.trim().to_owned()))).await
        }

        /// As [`Self::reviewed`], with the blocker written on the version
        /// `blob` of `login`, or on one it did not record.
        async fn reviewed_in(
            &self,
            publish: bool,
            text: &str,
            blob: Option<String>,
        ) -> (ReviewId, CommitId) {
            let path = &self.workspace.path;
            std::fs::write(path.join("login"), text).unwrap();
            crate::test_support::commit(path, "login");
            let head: CommitId = crate::test_support::git(path, &["rev-parse", "HEAD"])
                .trim()
                .into();
            let worktrees = crate::daemon::Daemon::worktrees(&*self.daemon);
            let base = worktrees.diff_base(&self.workspace.id).await.unwrap();
            let target = ReviewTarget::Pr {
                url: PULL.parse().unwrap(),
                head: "fix-login".into(),
                base: "main".into(),
                publish,
            };
            let (records, workspace, commit) = (
                self.records.clone(),
                self.workspace.id.clone(),
                head.clone(),
            );
            let id = (self.reviews.store)
                .write(move |tx| {
                    let reviewer = (&SpaceId::from(REVIEWER), &"claude".into());
                    let commits = Commits {
                        head: &commit,
                        base: &base,
                    };
                    let now = UnixTime::from_seconds(1);
                    let id = store::request(tx, &workspace, &target, reviewer, commits, now)?;
                    let code = [FindingCode {
                        commit: commit.clone(),
                        at: CodeAt {
                            path: "login".into(),
                            lines: Some(Lines { start: 1, end: 2 }),
                            blob,
                        },
                        snippet: None,
                    }];
                    let finding = FindingThread {
                        review: id,
                        reviewer: &REVIEWER.into(),
                        workspace: &workspace,
                        severity: Severity::Blocker,
                        title: "Unbounded retries",
                        body: "Cap them.",
                        code: &code,
                    };
                    records.open_finding(tx, &finding)?;
                    Ok(id)
                })
                .await
                .unwrap();
            (id, head)
        }

        /// Submit review `id` as its reviewer does.
        async fn submit_reviewed(&self, id: ReviewId) {
            let (records, workspace) = (self.records.clone(), self.workspace.id.clone());
            let moved = (self.reviews.store)
                .write(move |tx| {
                    let submitted = Submitted {
                        commits: None,
                        summary: Some("One blocker."),
                        approve: false,
                    };
                    let now = UnixTime::from_seconds(2);
                    store::submit(tx, &*records, id, &workspace, &submitted, now)
                })
                .await
                .unwrap();
            store::ensure_moved(moved).unwrap();
        }
    }

    #[tokio::test]
    async fn a_finding_on_an_uncommitted_or_unrecorded_version_of_its_file_goes_in_the_body() {
        for recorded in [true, false] {
            let fixture = fixture().await;
            let path = &fixture.workspace.path;
            let unsaved = crate::test_support::git(path, &["hash-object", "--stdin"]);
            let blob = recorded.then(|| unsaved.trim().to_owned());
            let (id, _) = fixture.reviewed_in(false, "one\ntwo\n", blob).await;
            fixture.submit_reviewed(id).await;
            fixture.reviews.publish(&*fixture.daemon, id).await.unwrap();
            let posted = fixture.recorded.posted.lock().unwrap().clone();
            let [(_, review)] = posted.as_slice() else {
                panic!("one review is posted: {posted:?}");
            };
            assert!(review.comments.is_empty(), "{review:?}");
        }
    }

    #[tokio::test]
    async fn a_review_whose_post_went_unanswered_stays_unconfirmed() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(false, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let failures = &fixture.recorded.post_failures;
        failures.lock().unwrap().push_back(PostFailure::Unanswered);
        let refused = fixture
            .reviews
            .publish(&*fixture.daemon, id)
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("check the PR"), "{refused}");
        let review = fixture.reviews.review(&*fixture.daemon, id).await.unwrap();
        let publication = &review.published;
        assert!(
            matches!(publication, Some(Publication::Sending { .. })),
            "{publication:?}"
        );
        let again = fixture.reviews.publish(&*fixture.daemon, id).await;
        assert!(again.is_err());
        assert_eq!(fixture.recorded.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_published_review_is_of_its_commit_with_a_line_comment_on_its_finding() {
        let fixture = fixture().await;
        let (id, head) = fixture.reviewed(false, "one\ntwo\nthree\n").await;
        fixture.submit_reviewed(id).await;
        let published = fixture.reviews.publish(&*fixture.daemon, id).await.unwrap();
        let url = PULL.to_owned();
        assert_eq!(
            published[0].published,
            Some(Publication::Published { url: url.clone() })
        );
        let posted = fixture.recorded.posted.lock().unwrap().clone();
        let [(pull, review)] = posted.as_slice() else {
            panic!("one review is posted: {posted:?}");
        };
        assert_eq!(pull.to_string(), url);
        let of = review.of.as_ref().expect("the review names its commit");
        assert_eq!(of.commit, head);
        assert!(of.patch.contains("+two"), "{}", of.patch);
        let lines: Vec<(&str, u64)> = (review.comments.iter())
            .map(|comment| (comment.path.as_str(), comment.line))
            .collect();
        assert_eq!(lines, [("login", 2)]);

        let again = fixture.reviews.publish(&*fixture.daemon, id).await;
        let error = again.expect_err("a published review is refused");
        assert!(error.to_string().contains("already published"), "{error}");
    }

    #[tokio::test]
    async fn a_review_its_request_asked_to_publish_publishes_once_submitted() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(true, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let reviews = &fixture.reviews;
        reviews.publish_requested(&*fixture.daemon, id, true).await;
        assert_eq!(fixture.recorded.posted.lock().unwrap().len(), 1);

        let (unasked, _) = fixture.reviewed(false, "one\nthree\n").await;
        fixture.submit_reviewed(unasked).await;
        reviews
            .publish_requested(&*fixture.daemon, unasked, true)
            .await;
        assert_eq!(fixture.recorded.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_review_the_forge_took_stays_published_whatever_failed_after() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(false, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let failures = &fixture.recorded.post_failures;
        failures
            .lock()
            .unwrap()
            .push_back(PostFailure::AfterSending);
        let published = fixture.reviews.publish(&*fixture.daemon, id).await.unwrap();
        let publication = &published[0].published;
        assert!(
            matches!(publication, Some(Publication::Published { .. })),
            "{publication:?}"
        );
        assert!(fixture.reviews.publish(&*fixture.daemon, id).await.is_err());
        assert_eq!(fixture.recorded.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_publication_is_on_record_before_the_forge_receives_it() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(false, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (store, recorded) = (fixture.reviews.store.clone(), seen.clone());
        *fixture.recorded.on_post.lock().unwrap() = Some(Box::new(move || {
            let key = shoal_store::Key::new(id.to_string());
            let state = store.state();
            let review = state.get::<crate::store::records::ReviewKind>(&key);
            *recorded.lock().unwrap() = review.and_then(|review| review.published.clone());
        }));
        fixture.reviews.publish(&*fixture.daemon, id).await.unwrap();
        let seen = seen.lock().unwrap().take();
        assert!(
            matches!(
                seen,
                Some(crate::store::records::StoredPublication::Sending { .. })
            ),
            "{}",
            seen.is_some()
        );
    }

    #[tokio::test]
    async fn a_publication_a_restart_left_unconfirmed_is_not_posted_again() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(false, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let sending = Publication::Sending { url: PULL.into() };
        (fixture.reviews.store)
            .write(move |tx| {
                store::set_published(tx, id, &sending);
                Ok(())
            })
            .await
            .unwrap();
        let refused = fixture.reviews.publish(&*fixture.daemon, id).await;
        let error = refused.expect_err("an unconfirmed publication is refused");
        assert!(error.to_string().contains("may already be on"), "{error}");
        assert!(fixture.recorded.posted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn two_publishes_at_once_post_the_review_once() {
        let fixture = fixture().await;
        let (id, _) = fixture.reviewed(false, "one\ntwo\n").await;
        fixture.submit_reviewed(id).await;
        let (reviews, daemon) = (&fixture.reviews, &*fixture.daemon);
        let (first, second) =
            tokio::join!(reviews.publish(daemon, id), reviews.publish(daemon, id));
        assert_ne!(first.is_ok(), second.is_ok(), "{first:?} {second:?}");
        assert_eq!(fixture.recorded.posted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_failure_holds_back_the_rest_of_its_series_for_a_retry() {
        let fixture = fixture().await;
        let lead = fixture.series(&["first", "second"]).await;
        let failures = &fixture.recorded.post_failures;
        failures.lock().unwrap().push_back(PostFailure::Refused);
        let refused = fixture.reviews.publish(&*fixture.daemon, lead).await;
        assert!(refused.is_err());
        assert!(fixture.recorded.posted.lock().unwrap().is_empty());

        let published = fixture
            .reviews
            .publish(&*fixture.daemon, lead)
            .await
            .unwrap();
        assert_eq!(published.len(), 2);
        let posted = fixture.recorded.posted.lock().unwrap().clone();
        let commits: Vec<Option<CommitId>> = (posted.iter())
            .map(|(_, review)| review.of.as_ref().map(|of| of.commit.clone()))
            .collect();
        let heads: Vec<Option<CommitId>> =
            published.iter().map(|review| review.head.clone()).collect();
        assert_eq!(commits, heads);
    }

    impl Fixture {
        /// A finished series of reviews, one of each new commit of a file
        /// named in `files`; the series' first review.
        async fn series(&self, files: &[&str]) -> ReviewId {
            let path = &self.workspace.path;
            let worktrees = crate::daemon::Daemon::worktrees(&*self.daemon);
            let base = worktrees.diff_base(&self.workspace.id).await.unwrap();
            let mut commits = Vec::new();
            for file in files {
                let parent = crate::test_support::git(path, &["rev-parse", "HEAD"]);
                std::fs::write(path.join(file), format!("{file}\n")).unwrap();
                crate::test_support::commit(path, file);
                let commit = crate::test_support::git(path, &["rev-parse", "HEAD"]);
                commits.push(crate::git::series::SeriesCommit {
                    commit: commit.trim().into(),
                    parent: parent.trim().into(),
                    subject: (*file).to_owned(),
                    patch_id: format!("patch of {file}"),
                });
            }
            let head = (commits.last().unwrap().commit).clone();
            let target = ReviewTarget::Pr {
                url: PULL.parse().unwrap(),
                head: "fix-login".into(),
                base: "main".into(),
                publish: false,
            };
            let workspace = self.workspace.id.clone();
            let lead = (self.reviews.store)
                .write(move |tx| {
                    let reviewer = (&SpaceId::from(REVIEWER), &"claude".into());
                    let series = Commits {
                        head: &head,
                        base: &base,
                    };
                    let now = UnixTime::from_seconds(1);
                    store::request_series(
                        tx,
                        &workspace,
                        &target,
                        reviewer,
                        (series, &commits),
                        now,
                    )
                })
                .await
                .unwrap();
            for id in [lead, ReviewId(lead.0 + 1)] {
                self.submit_reviewed(id).await;
            }
            lead
        }
    }
}
