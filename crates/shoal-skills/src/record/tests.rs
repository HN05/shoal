use super::*;

#[test]
fn a_record_round_trips_through_its_directory() {
    let directory = tempfile::tempdir().unwrap();
    assert_eq!(Record::load(directory.path()).unwrap(), None);
    let record = Record {
        managed: BTreeSet::from(["pdf".to_owned()]),
        files: BTreeMap::from([(
            "pdf".to_owned(),
            BTreeSet::from(["scripts/fill.py".to_owned()]),
        )]),
        shadowed: BTreeSet::from(["notes".to_owned()]),
    };
    record.save(directory.path()).unwrap();
    assert_eq!(Record::load(directory.path()).unwrap(), Some(record));
}

#[test]
fn every_skill_a_previous_release_recorded_is_managed() {
    let record =
        Record::parse(r#"{"skills": {"shoal": "kept", "retired": {"sha256": "2a51d354"}}}"#)
            .unwrap();
    assert_eq!(
        record.managed,
        BTreeSet::from(["retired".to_owned(), "shoal".to_owned()])
    );
    assert!(record.shadowed.is_empty());
}

#[test]
fn a_name_that_is_no_path_component_is_refused() {
    for text in [
        r#"{"managed": ["../escape"]}"#,
        r#"{"managed": [], "shadowed": [".."]}"#,
        r#"{"skills": {"a/b": "kept"}}"#,
        r#"{"managed": ["pdf"], "files": {"pdf": ["../../.bashrc"]}}"#,
    ] {
        assert!(Record::parse(text).is_err(), "{text}");
    }
}
