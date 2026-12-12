use super::RunnerLabels;

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn runner(workspace_containers: bool) -> RunnerLabels {
    RunnerLabels {
        names: labels(&["shoal", "linux", "docker"]),
        workspace_containers,
    }
}

#[test]
fn a_runner_takes_a_job_whose_labels_it_has() {
    assert!(runner(false).take(&labels(&["shoal", "linux"])));
    assert!(runner(false).take(&labels(&["docker"])));
    assert!(!runner(true).take(&labels(&["shoal", "macos"])));
}

#[test]
fn a_workspace_in_containers_needs_a_runner_that_runs_one() {
    let job = labels(&["shoal", "docker"]);
    assert!(runner(true).take(&job));
    assert!(!runner(false).take(&job));
}
