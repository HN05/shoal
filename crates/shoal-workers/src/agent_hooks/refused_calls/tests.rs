use super::*;

#[test]
fn a_batch_takes_the_records_of_its_own_calls_and_then_the_directory() {
    let temp = tempfile::tempdir().unwrap();
    let records = Records(temp.path().join(refused_calls::RECORDS));
    records.add("toolu_01").unwrap();
    records.add("toolu_02").unwrap();
    assert!(!records.take(&["toolu_03".to_owned()]));
    assert!(records.take(&["toolu_01".to_owned(), "toolu_03".to_owned()]));
    // A call from another batch, such as a subagent's, keeps its record.
    assert!(records.0.is_dir());
    assert!(records.take(&["toolu_02".to_owned()]));
    assert!(!records.0.exists());
}

#[test]
fn a_call_id_that_is_no_file_name_is_not_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let records = Records(temp.path().join(refused_calls::RECORDS));
    for call in ["", "../escape", "a/b"] {
        records.add(call).unwrap();
    }
    assert!(!records.0.exists());
    assert!(!temp.path().join("escape").exists());
}
