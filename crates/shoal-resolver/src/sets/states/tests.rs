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
fn a_pr_s_checks_come_from_its_runs_or_those_on_its_branch() {
    let on = |state: &str, pull: Option<u64>, branch: &str| {
        let mut run = pull_run("ci.yml", state, pull);
        run.branch = Some(branch.to_owned());
        run
    };
    let runs = [
        on("running", Some(43), "fix-ui"),
        on("failed", Some(42), "fix"),
        on("finished", None, "other"),
        on("failed", None, "unnumbered"),
    ];
    assert_eq!(
        of_pr_checks(&runs, 42, Some(&summary("fix", None))),
        Some(Filter::Failing)
    );
    assert_eq!(
        of_pr_checks(&runs, 43, Some(&summary("fix-ui", None))),
        Some(Filter::Pending)
    );
    assert_eq!(
        of_pr_checks(&runs, 50, Some(&summary("unnumbered", None))),
        Some(Filter::Failing)
    );
    assert_eq!(of_pr_checks(&runs, 51, None), None);
}

fn at(workflow: &str, state: &str, commit: char) -> Run {
    let mut run: Run = serde_json::from_value(json!({
        "url": "https://forge.example/team/shoal/actions/runs/1",
        "workflow": workflow,
        "state": state,
        "commit": commit.to_string().repeat(40),
    }))
    .unwrap();
    run.pull_head = run.commit.clone();
    run
}

#[test]
fn only_the_runs_at_a_pr_s_newest_commit_count() {
    let runs = [
        at("ci.yml", "finished", 'b'),
        at("deploy.yml", "failed", 'a'),
        at("ci.yml", "failed", 'a'),
    ];
    assert_eq!(of_checks(&runs), Some(Filter::Passing));
}

#[test]
fn a_run_that_waits_for_approval_is_queued_not_passed() {
    let mut held = run("ci.yml", "finished");
    held.waiting = true;
    assert_eq!(of_run(&held), Filter::Queued);
    assert_eq!(of_checks(&[held]), Some(Filter::Pending));
}

fn summary(head: &str, commit: Option<char>) -> PrSummary {
    serde_json::from_value(json!({
        "head": head,
        "base": "main",
        "draft": false,
        "head_commit": commit.map(|commit| commit.to_string().repeat(40)),
    }))
    .unwrap()
}

#[test]
fn a_listed_head_commit_counts_only_its_own_runs() {
    let mut old = at("ci.yml", "finished", 'a');
    old.pull = Some(serde_json::from_value(json!(42)).unwrap());
    let runs = [old];
    assert_eq!(
        of_pr_checks(&runs, 42, Some(&summary("fix", Some('a')))),
        Some(Filter::Passing)
    );
    assert_eq!(
        of_pr_checks(&runs, 42, Some(&summary("fix", Some('b')))),
        None
    );
}

#[test]
fn a_run_reported_failed_but_cancelled_is_cancelled() {
    let mut cancelled = run("ci.yml", "failed");
    cancelled.result = Some(shoal_forge_types::ci::check_state::CheckState::Cancelled);
    assert_eq!(of_run(&cancelled), Filter::Cancelled);
    assert_eq!(of_run(&run("ci.yml", "failed")), Filter::Failed);
}

/// A ready space's state with its agent at `agent`, blocked or done as
/// given, as its machine reports it.
fn reported(agent: serde_json::Value, blocked: bool, done: bool) -> SpaceState {
    let done = done.then(|| json!({"head": "a".repeat(40), "cleanup": true, "integrated": false}));
    serde_json::from_value(json!({
        "presence": {"state": "ready"},
        "agent": agent,
        "work": {"blocked": blocked, "done": done},
        "retention": [],
    }))
    .unwrap()
}

#[test]
fn a_reported_state_gives_the_agents_turn_or_stage() {
    let of = |agent: serde_json::Value| {
        of_space(Some(&reported(agent, false, false)), ListStatus::Working)
    };
    assert_eq!(
        of(json!({"state": "running", "turn": "working"})),
        [Filter::Working]
    );
    assert_eq!(
        of(json!({"state": "running", "turn": "waiting"})),
        [Filter::Waiting]
    );
    assert_eq!(
        of(json!({"state": "running", "turn": "idle"})),
        [Filter::Idle]
    );
    assert_eq!(of(json!({"state": "stopped"})), [Filter::Stopped]);
    assert_eq!(
        of(json!({"state": "queued", "start": "launch"})),
        [Filter::Queued]
    );
    assert_eq!(of(json!({"state": "none"})), []);
}

#[test]
fn a_reported_state_adds_blocked_and_done_to_the_agents_stage() {
    let stopped = json!({"state": "stopped"});
    let both = of_space(Some(&reported(stopped, true, true)), ListStatus::Finished);
    assert_eq!(both, [Filter::Stopped, Filter::Blocked, Filter::Done]);
    let ready = of_space(
        Some(&reported(json!({"state": "none"}), false, false)),
        ListStatus::Ready,
    );
    assert_eq!(ready, [Filter::Ready]);
}
