use super::*;

fn words(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn a_handed_over_start_names_its_workspace_and_launch_before_its_command() {
    let own = words(&[
        "demo", "start", "-w", "3", "site", "--", "npm", "-w", "web", "--launch", "x",
    ]);
    let resumed = resume_arguments(own, &SpaceId::from("work"), "launch");
    let expected = words(&[
        "demo",
        "start",
        "site",
        "--workspace",
        "work",
        "--launch",
        "launch",
        "--",
        "npm",
        "-w",
        "web",
        "--launch",
        "x",
    ]);
    assert_eq!(resumed, expected);
    // A space an issue or PR selected is named by its ID instead.
    let by_item = words(&[
        "demo", "start", "--pr", "21", "site", "--", "npm", "-w", "web", "--launch", "x",
    ]);
    assert_eq!(
        resume_arguments(by_item, &SpaceId::from("work"), "launch"),
        expected
    );
    // Handed over again, it keeps one of each, and its command as given.
    let again = resume_arguments(resumed, &SpaceId::from("work"), "launch");
    assert_eq!(again, expected);
}
