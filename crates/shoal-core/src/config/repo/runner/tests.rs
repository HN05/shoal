use super::*;

#[test]
fn labels_take_the_hosts_system_and_architecture_once_each() {
    let configured = ["shoal", "{os}", "{os}-{arch}", "gpu", "linux"].map(str::to_owned);
    assert_eq!(
        runner_labels(&configured, "linux", "x86_64", false),
        ["shoal", "linux", "linux-x86_64", "gpu"]
    );
}

#[test]
fn the_container_label_stays_only_on_a_host_that_runs_containers() {
    let configured = ["shoal", "docker"].map(str::to_owned);
    assert_eq!(
        runner_labels(&configured, "linux", "x86_64", true),
        ["shoal", "docker"]
    );
    assert_eq!(
        runner_labels(&configured, "linux", "x86_64", false),
        ["shoal"]
    );
}

#[test]
fn a_default_image_with_a_space_is_refused() {
    let runner = RunnerConfig {
        default_image: Some("node lts".into()),
        ..RunnerConfig::default()
    };
    assert!(runner.validate().is_err());
}
