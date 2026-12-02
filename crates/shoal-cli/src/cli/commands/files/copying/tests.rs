use super::*;
use shoal_protocol::files::{AttachedTo, Attacher, FileSource, KeptCopy};

fn file(id: i64, name: &str) -> AttachedFile {
    AttachedFile {
        id,
        space: AttachedTo {
            id: "w".into(),
            name: "audit".into(),
            kind: crate::model::SpaceKind::Workspace,
        },
        source: FileSource::Result,
        name: name.into(),
        title: None,
        copy: KeptCopy::Elsewhere {
            machine: "fedora".into(),
        },
        bytes: 1,
        created_at: crate::time::UnixTime::from_seconds(0),
        attached_by: Attacher::User,
        session: None,
        expires_at: None,
    }
}

#[test]
fn each_file_goes_into_the_directory_by_its_name() {
    let directory = tempfile::tempdir().unwrap();
    let files = [file(1, "results.md"), file(2, "times.tsv")];
    let copies = destinations(&[&files[0], &files[1]], directory.path(), false).unwrap();
    let paths: Vec<_> = copies.iter().map(|(_, path)| path.clone()).collect();
    let expected = [
        directory.path().join("results.md"),
        directory.path().join("times.tsv"),
    ];
    assert_eq!(paths, expected);
}

#[test]
fn an_existing_file_is_refused_unless_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("results.md"), "mine").unwrap();
    let files = [file(1, "results.md")];
    let error = destinations(&[&files[0]], directory.path(), false).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("--force"), "{error}");
    assert!(destinations(&[&files[0]], directory.path(), true).is_ok());
}

#[test]
fn two_files_of_one_name_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let files = [file(1, "results.md"), file(2, "results.md")];
    let error = destinations(&[&files[0], &files[1]], directory.path(), true).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("record ID"), "{error}");
}
