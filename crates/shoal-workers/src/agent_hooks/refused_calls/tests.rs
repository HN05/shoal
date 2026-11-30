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
fn a_record_survives_another_hooks_removal_of_the_empty_directory() {
    let temp = tempfile::tempdir().unwrap();
    let records = Records(temp.path().join(refused_calls::RECORDS));
    let calls: Vec<String> = (0..300).map(|n| format!("toolu_{n}")).collect();
    let done = std::sync::atomic::AtomicBool::new(false);
    let added = std::thread::scope(|scope| {
        // Each failed write needs a removal of the empty directory, so no
        // more removals than an add retries keep the outcome from depending
        // on how often the race wins on a loaded runner.
        scope.spawn(|| {
            let mut removals = 0;
            while removals < WRITE_ATTEMPTS && !done.load(std::sync::atomic::Ordering::Relaxed) {
                removals += u32::from(std::fs::remove_dir(&records.0).is_ok());
            }
        });
        // Stop the removing thread whether or not every add succeeds, so a
        // failure ends the test rather than leaving the scope waiting.
        let added = calls.iter().try_for_each(|call| records.add(call));
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        added
    });
    added.unwrap();
    let recorded = std::fs::read_dir(&records.0).unwrap().count();
    assert_eq!(recorded, calls.len());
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

#[test]
fn only_the_errors_of_a_removed_directory_write_a_record_again() {
    use std::io::{Error, ErrorKind};
    // macOS fails the write with `Invalid argument` (EINVAL) as well.
    let kinds = [ErrorKind::NotFound, ErrorKind::InvalidInput];
    assert!(kinds.into_iter().all(|kind| vanished(&Error::from(kind))));
    assert!(!vanished(&Error::from(ErrorKind::PermissionDenied)));
}
