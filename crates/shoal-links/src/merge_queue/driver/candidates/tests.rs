use std::fs;
use std::ops::ControlFlow::{Break, Continue};
use std::path::{Path, PathBuf};

use shoal_core::test_support::{commit_as, git, repository_with};
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::ci::{JobState, checks::CommitCheck};
use shoal_forge_types::items::action::MergeMethod;
use shoal_forge_types::numbers::RunNumber;
use shoal_git::candidate;
use shoal_refs::CommitId;

use super::{batch, candidate_check, replayed_prs};
use crate::merge_queue::snapshot::{CandidateCheck, CandidateInputs, PrHead, Replay};

#[test]
fn a_candidates_cancelled_check_names_the_run_it_links() {
    let forge = ForgeRepo::parse("https://codeberg.org/team/repo").unwrap();
    let read = |state, target: &str| {
        let check = CommitCheck {
            name: "ci / test".to_owned(),
            state,
            target: target.to_owned(),
        };
        candidate_check(&forge, &check)
    };
    let job = "https://codeberg.org/team/repo/actions/runs/12/jobs/0";
    assert_eq!(read(JobState::Waiting, job), CandidateCheck::Pending);
    assert_eq!(read(JobState::Running, job), CandidateCheck::Pending);
    assert_eq!(read(JobState::Finished, job), CandidateCheck::Passed);
    assert_eq!(read(JobState::Failed, job), CandidateCheck::Failed);
    let cancelled = |run| CandidateCheck::Cancelled { run };
    let run = Some(RunNumber::new(12));
    assert_eq!(read(JobState::Cancelled, job), cancelled(run));
    let elsewhere = "https://ci.example/12";
    assert_eq!(read(JobState::Cancelled, elsewhere), cancelled(None));
}

/// A repository whose `version` file holds a number each change picks.
struct Versions {
    _root: tempfile::TempDir,
    repo: PathBuf,
}

impl Versions {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let files = [
            ("version", "7\n"),
            ("tracked", "initial\n"),
            (".shoal.toml", "[conflicts]\nsensitive = ['version']\n"),
        ];
        let repo = repository_with(root.path(), "repo", &files);
        Self { _root: root, repo }
    }

    fn head(&self) -> CommitId {
        CommitId::from(git(&self.repo, &["rev-parse", "HEAD"]).trim().to_owned())
    }

    /// Commits `version` at `number` and work of its own on `branch`, from
    /// `main`, and returns its head.
    fn bump(&self, branch: &str, number: u32) -> CommitId {
        git(&self.repo, &["switch", "-q", "-c", branch, "main"]);
        self.write(
            "version",
            &format!("{number}\n"),
            &format!("{branch}: bump"),
        );
        self.write(branch, "work\n", &format!("{branch}: work"));
        let head = self.head();
        git(&self.repo, &["switch", "-q", "main"]);
        head
    }

    fn write(&self, file: &str, text: &str, subject: &str) {
        fs::write(self.repo.join(file), text).unwrap();
        commit_as(&self.repo, file, subject);
    }

    async fn replay(&self, prs: &[&CommitId]) -> Replay {
        self.replay_on(self.head(), prs).await
    }

    async fn replay_on(&self, base: CommitId, prs: &[&CommitId]) -> Replay {
        let inputs = CandidateInputs {
            base,
            method: MergeMethod::Squash,
            prs: (prs.iter().zip(1..))
                .map(|(head, number)| PrHead {
                    number,
                    head: (*head).clone(),
                    message: format!("PR {number}"),
                })
                .collect(),
        };
        replay(&self.repo, &inputs).await
    }
}

async fn replay(repo: &Path, inputs: &CandidateInputs) -> Replay {
    let built = candidate::build(repo, &inputs.base, &batch(inputs).unwrap())
        .await
        .unwrap();
    match replayed_prs(repo, inputs, built.prs).await.unwrap() {
        Break(left_out) => left_out,
        Continue(lasts) => Replay::Built {
            tip: built.tip,
            lasts,
            checks: Default::default(),
        },
    }
}

fn changed_on_both_sides(number: u64, ahead: &[u64]) -> Replay {
    Replay::ChangedOnBothSides {
        number,
        files: vec!["version".to_owned()],
        ahead: ahead.to_vec(),
    }
}

#[tokio::test]
async fn a_pr_that_takes_the_number_the_default_branch_took_is_left_out() {
    let versions = Versions::new();
    let pr = versions.bump("pr", 8);
    versions.write("version", "8\n", "main: bump");
    assert_eq!(versions.replay(&[&pr]).await, changed_on_both_sides(1, &[]));
}

#[tokio::test]
async fn of_two_prs_that_take_one_number_the_second_is_left_out() {
    let versions = Versions::new();
    let first = versions.bump("first", 8);
    let second = versions.bump("second", 8);
    assert!(matches!(
        versions.replay(&[&first]).await,
        Replay::Built { .. }
    ));
    assert_eq!(
        versions.replay(&[&first, &second]).await,
        changed_on_both_sides(2, &[1])
    );
}

#[tokio::test]
async fn a_pr_that_bumps_past_the_default_branchs_number_is_replayed() {
    let versions = Versions::new();
    versions.write("version", "8\n", "main: bump");
    let pr = versions.bump("pr", 9);
    versions.write("tracked", "main\n", "main: work");
    assert!(matches!(
        versions.replay(&[&pr]).await,
        Replay::Built { .. }
    ));
}

#[tokio::test]
async fn a_pr_ahead_that_leaves_the_file_alone_is_not_named() {
    let versions = Versions::new();
    git(&versions.repo, &["switch", "-q", "-c", "other", "main"]);
    versions.write("other", "work\n", "other: work");
    let other = versions.head();
    git(&versions.repo, &["switch", "-q", "main"]);
    let pr = versions.bump("pr", 8);
    versions.write("version", "8\n", "main: bump");
    assert_eq!(
        versions.replay(&[&other, &pr]).await,
        changed_on_both_sides(2, &[])
    );
}

#[tokio::test]
async fn a_candidate_checks_the_files_its_base_lists_after_the_list_changed() {
    let versions = Versions::new();
    let pr = versions.bump("pr", 8);
    versions.write("version", "8\n", "main: bump");
    let listed = versions.head();
    versions.write(".shoal.toml", "", "main: list nothing");

    assert_eq!(
        versions.replay_on(listed, &[&pr]).await,
        changed_on_both_sides(1, &[])
    );
    assert!(matches!(
        versions.replay(&[&pr]).await,
        Replay::Built { .. }
    ));
}
