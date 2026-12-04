use super::*;

fn words(arguments: &[&str]) -> Vec<OsString> {
    arguments.iter().map(OsString::from).collect()
}

/// The arguments a dump given `given` resumes with after entry 7 of the
/// space `worker`.
fn resumed_in_worker(given: &[&str]) -> Vec<OsString> {
    let space = SpaceSelector::id(&"worker".into());
    resumed(words(given), Sequence::new(7), Some(space))
}

#[test]
fn a_resumed_dump_reads_on_after_its_last_entry_in_the_space_it_read() {
    let expected = words(&["daemon", "dump", "--since", "7", "--space", "worker"]);
    for given in [
        &["daemon", "dump", "-s", "3"][..],
        &["daemon", "dump", "-s3"],
        &["daemon", "dump", "--space", "3", "--since", "2"],
        &["daemon", "dump", "--space=3"],
        &["daemon", "dump", "--pr", "21"],
        &["daemon", "dump", "--issue=4117"],
        &["daemon", "dump", "-i", "4117"],
    ] {
        assert_eq!(resumed_in_worker(given), expected, "given {given:?}");
    }
}

#[test]
fn a_resumed_dump_of_every_space_names_none() {
    let resumed = resumed(words(&["daemon", "dump"]), Sequence::new(7), None);

    assert_eq!(resumed, words(&["daemon", "dump", "--since", "7"]));
}
