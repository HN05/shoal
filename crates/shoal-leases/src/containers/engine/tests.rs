use super::*;

fn options(options: &[&str]) -> Vec<String> {
    options.iter().map(|option| (*option).to_owned()).collect()
}

#[test]
fn a_runtime_that_lists_rootless_runs_rootless() {
    let docker = options(&[
        "name=seccomp,profile=builtin",
        "name=rootless",
        "name=cgroupns",
    ]);
    assert_eq!(mode_of(&docker), RuntimeMode::Rootless);
    let rootful = options(&["name=seccomp,profile=builtin", "name=cgroupns"]);
    assert_eq!(mode_of(&rootful), RuntimeMode::Rootful);
    assert_eq!(mode_of(&[]), RuntimeMode::Rootful);
}
