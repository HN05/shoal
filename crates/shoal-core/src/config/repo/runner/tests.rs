use super::*;

#[test]
fn labels_take_the_hosts_system_and_architecture_once_each() {
    let configured = ["shoal", "{os}", "{os}-{arch}", "gpu", "linux"].map(str::to_owned);
    assert_eq!(
        runner_labels(&configured, "linux", "x86_64"),
        ["shoal", "linux", "linux-x86_64", "gpu"]
    );
}
