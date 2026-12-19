use super::*;

#[test]
fn failed_tests_come_from_each_test_runner_s_failure_lines() {
    let log = "\
        PASS [   0.861s] (3129/3915) shoal-daemon tests::reattaches
        FAIL [   0.772s] (3130/3915) shoal-daemon tests::requires_identities
     SIGSEGV [   0.100s] shoal-git tests::crashes
     TIMEOUT [  60.002s] (3131/3915) shoal-hub tests::hangs
 TRY 1 FAIL [   0.010s] shoal-store tests::flaky
 TRY 2 PASS [   0.010s] shoal-store tests::flaky
     Summary [ 263.200s] 3915 tests run: 3912 passed, 3 failed
        FAIL [   0.772s] shoal-daemon tests::requires_identities
test result: FAILED. 0 passed; 1 failed
test crates/shoal-core/src/lib.rs - Example (line 10) ... FAILED
test tests::passes ... ok
FAIL: test_bump (test_release.ReleaseTests.test_bump)
ERROR: test_tag (test_release.ReleaseTests.test_tag)
FAIL: test_kinds (test_samples.SampleTests.test_kinds) (kind='pr')
FAILED tests/test_app.py::test_login - AssertionError: 1 != 2
FAILED to start the server
ERROR: Could not find a version that satisfies the requirement app (from versions: none)
";
    let failed = FailedTests::in_log(log);
    assert_eq!(
        failed.names,
        [
            "shoal-daemon tests::requires_identities",
            "shoal-git tests::crashes",
            "shoal-hub tests::hangs",
            "crates/shoal-core/src/lib.rs - Example (line 10)",
            "test_bump (test_release.ReleaseTests.test_bump)",
            "test_tag (test_release.ReleaseTests.test_tag)",
            "test_kinds (test_samples.SampleTests.test_kinds) (kind='pr')",
            "tests/test_app.py::test_login",
        ]
    );
}

#[test]
fn failed_tests_are_bounded_and_counted() {
    let log: String = (0..LISTED_TESTS + 3)
        .map(|test| format!("FAIL [ 0.1s] app {test}{}\n", "x".repeat(TEST_NAME_BYTES)))
        .collect();
    let failed = FailedTests::in_log(&log);
    assert_eq!((failed.names.len(), failed.unlisted), (LISTED_TESTS, 3));
    assert!(
        failed
            .names
            .iter()
            .all(|name| name.len() <= TEST_NAME_BYTES)
    );
    assert_eq!(
        failed.summary(2, TEST_NAME_BYTES),
        format!(
            "{}, {}, {} more",
            failed.names[0],
            failed.names[1],
            LISTED_TESTS + 1
        )
    );
}

#[test]
fn clauses_explain_only_an_ending_the_log_leaves_unexplained() {
    let failure = |ending| JobFailure {
        step: Some("Test".into()),
        ending: Some(ending),
        failed_tests: FailedTests::default(),
    };
    assert_eq!(
        failure(JobEnding::Reported).clauses(3, TEST_NAME_BYTES),
        ["failed step: Test"]
    );
    let clauses = failure(JobEnding::Cancelled).clauses(3, TEST_NAME_BYTES);
    assert!(clauses[1].contains("cancelled"), "{clauses:?}");
}
