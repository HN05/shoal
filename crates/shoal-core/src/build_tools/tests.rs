use super::*;

fn words(command: &[&str]) -> Vec<String> {
    command.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn a_run_takes_concurrency_through_the_tools_that_reach_it() {
    use BuildToolName::{Cargo, Xcode};
    let cases: [(&[Preset], &[&str], &[BuildToolName]); 6] = [
        (&[], &["cargo", "nextest", "run"], &[Cargo]),
        (
            &[],
            &["/home/me/.cargo/bin/cargo-nextest", "nextest", "run"],
            &[Cargo],
        ),
        (&[Preset::Cargo], &["cargo", "build"], &[]),
        (&[], &["xcodebuild", "test"], &[Xcode]),
        (&[Preset::Xcode], &["scripts/test.sh"], &[Xcode]),
        (&[Preset::Cargo], &["make", "test"], &[]),
    ];
    for (presets, command, tools) in cases {
        assert_eq!(
            taking_concurrency(presets, &words(command)),
            tools,
            "{presets:?} {command:?}"
        );
    }
}

#[test]
fn a_run_follows_the_jobserver_unless_all_its_tools_ignore_it() {
    use BuildToolName::{Cargo, Xcode};
    assert!(follows_jobserver(&[]));
    assert!(follows_jobserver(&[Cargo, Xcode]));
    assert!(!follows_jobserver(&[Xcode]));
}

#[test]
fn a_concurrency_applies_each_of_its_tools() {
    let concurrency = Concurrency {
        jobs: 3,
        tools: vec![BuildToolName::Cargo, BuildToolName::Xcode],
    };
    let command = [OsString::from("make")];
    let applied = apply(&concurrency, &command);
    let names: Vec<_> = applied.environment.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["NEXTEST_TEST_THREADS", xcode::JOBS_VARIABLE]);
    assert!(applied.environment.iter().all(|(_, jobs)| jobs == "3"));
}
