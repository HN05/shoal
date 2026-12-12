use serde_json::json;

use super::*;

fn claimed(repository: &str, handle: &str, execution: Option<&str>) -> ClaimedJob {
    ClaimedJob {
        id: handle.into(),
        repository_id: repository.into(),
        space_id: handle.into(),
        execution_id: execution.map(Into::into),
        launched_at: None,
        job: serde_json::from_value(json!({
            "job": {"handle": handle, "id": 1, "run": 1, "name": "rust", "labels": []},
            "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc",
                "trigger": "other"},
        }))
        .unwrap(),
        runner_id: None,
        taken: false,
    }
}

#[test]
fn an_execution_runs_a_claim_only_once_it_is_recorded_for_it() {
    let claims = [
        claimed("repo", "a", Some("run-1")),
        claimed("repo", "b", None),
    ];
    assert!(runs_in(&claims, &"run-1".into()));
    assert!(!runs_in(&claims, &"run-2".into()));
}

#[test]
fn a_repository_knows_only_the_handles_it_claimed() {
    let claims = [claimed("repo", "a", None), claimed("other", "b", None)];
    let repository = "repo".into();
    let handles: Vec<_> = handles_of(&claims, &repository).collect();
    assert_eq!(handles, ["a"]);
}

#[test]
fn a_claim_uses_its_workspace_only_until_the_runner_id_is_saved() {
    let mut executions = crate::daemon::RecordedExecutions::default();
    let mut job = claimed("repo", "a", None);
    assert!(!job.has_runner(&executions));
    executions.spaces.insert(job.space_id.clone());
    assert!(job.has_runner(&executions));
    job.execution_id = Some("run-1".into());
    assert!(!job.has_runner(&executions));
    executions.ids.insert("run-1".into());
    assert!(job.has_runner(&executions));
}

#[test]
fn only_a_job_that_asks_for_shoal_and_docker_runs_in_its_workspace_s_containers() {
    let labelled = |handle: &str, labels: &[&str]| ClaimedJob {
        job: QueuedJob {
            job: shoal_forge_types::ci::runner::WaitingJob {
                labels: labels.iter().map(|label| (*label).to_owned()).collect(),
                ..claimed("repo", handle, None).job.job
            },
            ..claimed("repo", handle, None).job
        },
        ..claimed("repo", handle, None)
    };
    let claims = [
        labelled("container", &["shoal", "docker"]),
        labelled("host", &["shoal"]),
        labelled("docker", &["docker"]),
    ];
    assert!(in_workspace_containers(&claims, &"container".into()));
    assert!(!in_workspace_containers(&claims, &"host".into()));
    assert!(!in_workspace_containers(&claims, &"docker".into()));
    assert!(!in_workspace_containers(&claims, &"unclaimed".into()));
}
