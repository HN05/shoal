use serde_json::json;

use super::*;

fn run(workflow: &str, state: &str) -> Run {
    pull_run(workflow, state, None)
}

fn pull_run(workflow: &str, state: &str, pull: Option<u64>) -> Run {
    serde_json::from_value(json!({
        "url": "https://forge.example/team/shoal/actions/runs/1",
        "workflow": workflow,
        "state": state,
        "pull": pull,
    }))
    .unwrap()
}

#[test]
fn the_newest_run_of_each_workflow_decides_a_prs_checks() {
    let fixed = [run("ci.yml", "finished"), run("ci.yml", "failed")];
    assert_eq!(of_checks(&fixed), Some(Filter::Passing));
    let failing = [run("ci.yml", "finished"), run("lint.yml", "failed")];
    assert_eq!(of_checks(&failing), Some(Filter::Failing));
    let pending = [run("ci.yml", "running"), run("lint.yml", "finished")];
    assert_eq!(of_checks(&pending), Some(Filter::Pending));
    assert_eq!(of_checks(&[]), None);
}

#[test]
fn a_space_without_a_reported_state_matches_its_status() {
    assert_eq!(of_space(None, ListStatus::NeedsInput), [Filter::Waiting]);
    assert_eq!(of_space(None, ListStatus::Ready), [Filter::Ready]);
    assert_eq!(of_space(None, ListStatus::Finished), [Filter::Done]);
    assert_eq!(of_space(None, ListStatus::Preparing), []);
}

#[test]
fn each_pr_s_checks_come_from_the_runs_it_ran() {
    let runs = [
        pull_run("ci.yml", "running", Some(43)),
        pull_run("ci.yml", "failed", Some(42)),
        pull_run("ci.yml", "finished", None),
    ];
    let checks = checks_by_pull(&runs);
    assert_eq!(checks.get(&42), Some(&Filter::Failing));
    assert_eq!(checks.get(&43), Some(&Filter::Pending));
    assert_eq!(checks.len(), 2);
}
