use super::*;
use shoal_protocol::test_support::elsewhere_file as file;

#[test]
fn each_file_goes_into_the_directory_by_its_name() {
    let directory = tempfile::tempdir().unwrap();
    let files = [file(1, "results.md"), file(2, "times.tsv")];
    let copies = destinations(&files, directory.path(), false, "--force").unwrap();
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
    let error = destinations(&files, directory.path(), false, "--force").unwrap_err();
    let error = error.to_string();
    assert!(error.contains("--force"), "{error}");
    assert!(destinations(&files, directory.path(), true, "--force").is_ok());
}

#[test]
fn two_files_of_one_name_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let files = [file(1, "results.md"), file(2, "results.md")];
    let error = destinations(&files, directory.path(), true, "--force").unwrap_err();
    let error = error.to_string();
    assert!(error.contains("record ID"), "{error}");
}
