use super::*;

fn words(command: &[&str]) -> Vec<OsString> {
    command.iter().map(OsString::from).collect()
}

#[test]
fn xcodebuild_takes_each_flag_it_lacks() {
    let applied = Xcode.apply(4, &words(&["/usr/bin/xcodebuild", "test", "-jobs", "8"]));
    assert_eq!(
        applied.arguments,
        [
            "-parallel-testing-worker-count",
            "4",
            "-maximum-concurrent-test-simulator-destinations",
            "1"
        ]
    );
    assert_eq!(applied.environment, [(JOBS_VARIABLE, "4".to_owned())]);
}

#[test]
fn a_script_takes_the_jobs_only_through_the_presets_wrapper() {
    let applied = Xcode.apply(4, &words(&["scripts/test.sh"]));
    assert!(applied.arguments.is_empty(), "{applied:?}");
    assert_eq!(applied.environment, [(JOBS_VARIABLE, "4".to_owned())]);
}
