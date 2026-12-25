use shoal_protocol::model::RunnerLabels;
use shoal_protocol::repository::OriginKey;

use super::Labels;

fn origin() -> OriginKey {
    OriginKey::of("example.com/owner/repo")
}

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn polled(names: &[&str], workspace_containers: bool) -> RunnerLabels {
    RunnerLabels {
        names: labels(names),
        workspace_containers,
    }
}

#[test]
fn a_runner_takes_a_job_whose_labels_it_polled_for_in_its_repository() {
    let mut kept = Labels::default();
    let server = "server".to_owned().into();
    kept.keep(&server, &origin(), polled(&["linux", "shoal"], false));
    assert!(kept.cover(&server, &origin(), &labels(&["shoal"])));
    assert!(!kept.cover(&server, &origin(), &labels(&["shoal", "macos"])));
    assert!(
        !kept.cover(
            &server,
            &OriginKey::of("example.com/owner/other"),
            &labels(&["shoal"])
        ),
        "a repository the machine never reported"
    );
    assert!(!kept.cover(&"mac".to_owned().into(), &origin(), &labels(&["shoal"])));
}

#[test]
fn a_workspace_in_containers_goes_only_to_a_runner_that_runs_one() {
    let mut kept = Labels::default();
    let (rootless, rootful) = ("rootless".to_owned().into(), "rootful".to_owned().into());
    kept.keep(&rootless, &origin(), polled(&["shoal", "docker"], true));
    kept.keep(&rootful, &origin(), polled(&["shoal", "docker"], false));
    let job = labels(&["shoal", "docker"]);
    assert!(kept.cover(&rootless, &origin(), &job));
    assert!(!kept.cover(&rootful, &origin(), &job));
    assert!(kept.cover(&rootful, &origin(), &labels(&["docker"])));
}

#[test]
fn a_later_report_replaces_the_labels() {
    let mut kept = Labels::default();
    let server = "server".to_owned().into();
    kept.keep(&server, &origin(), polled(&["shoal"], false));
    kept.keep(&server, &origin(), polled(&["linux"], false));
    assert!(!kept.cover(&server, &origin(), &labels(&["shoal"])));
}
