use crate::launches::repository::fixtures::{repository, says_removed, start_says_removed};
use crate::launches::run::*;

const RUN: &str = "https://github.com/team/repo/actions/runs/7";

fn run_on(branch: &str) -> Run {
    let run = serde_json::json!({ "url": RUN, "branch": branch, "state": "finished" });
    serde_json::from_value(run).unwrap()
}

#[tokio::test]
async fn a_run_s_branch_in_a_repository_removed_meanwhile_says_so() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path().join("removed"));
    let pushed = pushed_branch(&repo, &run_on("racing")).await;
    says_removed(&pushed.unwrap_err());
}

#[tokio::test]
async fn a_start_on_a_run_of_a_repository_removed_meanwhile_says_so() {
    start_says_removed(|repo| Launch {
        target: Some(StartTarget::Run(RUN.parse().unwrap())),
        repository: Some(repo.id.to_string()),
        ..Launch::default()
    })
    .await;
}
