use shoal_forge_types::backends::ForgeKind;

use super::*;

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_runner_takes_a_job_whose_labels_the_forge_matches_whatever_their_case() {
    let on = |kind| ForgeRepo::on(kind, "forge.example".into(), "team/repo", "https").unwrap();
    let runner = RunnerLabels {
        names: labels(&["shoal", "linux"]),
        workspace_containers: false,
    };
    let job = labels(&["Shoal", "LINUX"]);
    assert!(takes_as_matched(&on(ForgeKind::GitHub), &runner, &job));
    assert!(!takes_as_matched(&on(ForgeKind::Forgejo), &runner, &job));
}
