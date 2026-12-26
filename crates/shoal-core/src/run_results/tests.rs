use shoal_protocol::handed_runs::RunResult;

#[test]
fn a_written_result_reads_back_and_a_missing_one_reads_as_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.end");
    assert_eq!(super::read(&path).unwrap(), None);

    let result = RunResult {
        code: 0,
        seconds: 143,
    };
    super::write(&path, result).unwrap();

    assert_eq!(super::read(&path).unwrap(), Some(result));
}

#[test]
fn a_damaged_result_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.end");
    std::fs::write(&path, "{\"code\":").unwrap();

    assert!(super::read(&path).is_err());
}
