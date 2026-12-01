use super::*;

fn words(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn a_handed_over_start_names_its_workspace_and_launch_before_its_command() {
    let own = words(&[
        "demo", "start", "-w", "3", "site", "--", "npm", "run", "--port", "1",
    ]);
    let resumed = resume_arguments(own, &SpaceId::from("work"), "launch");
    let expected = [
        "demo",
        "start",
        "site",
        "--workspace",
        "work",
        "--launch",
        "launch",
        "--",
        "npm",
        "run",
        "--port",
        "1",
    ];
    assert_eq!(resumed, words(&expected));
    // Handed over again, it keeps one of each.
    let again = resume_arguments(resumed, &SpaceId::from("work"), "launch");
    assert_eq!(again, words(&expected));
}
