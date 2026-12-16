//! A finished review of a PR at a commit of the fixture's workspace,
//! with a blocker on one line, which publishing and sync start from.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::code::{CodeAt, Lines};
use shoal_protocol::reviews::{ReviewId, ReviewTarget, Severity};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use shoal_store::test_support::seeds;

use super::Fixture;
use crate::daemon::{FindingCode, FindingThread, ThreadRecords as _};
use crate::store::{self, Commits, Submitted};

pub(crate) const REVIEWER: &str = "reviewer";
pub(crate) const PULL: &str = "https://forge.example/team/repo/pulls/4";

/// The fixture, with the reviewer's workspace.
pub(crate) async fn reviewed_fixture() -> Fixture {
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
    pub(crate) async fn reviewed(&self, publish: bool, text: &str) -> (ReviewId, CommitId) {
        let path = &self.workspace.path;
        std::fs::write(path.join("login"), text).unwrap();
        let committed = crate::test_support::git(path, &["hash-object", "login"]);
        (self.reviewed_in(publish, text, Some(committed.trim().to_owned()))).await
    }

    /// As [`Self::reviewed`], with the blocker written on the version
    /// `blob` of `login`, or on one it did not record.
    pub(crate) async fn reviewed_in(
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
    pub(crate) async fn submit_reviewed(&self, id: ReviewId) {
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
