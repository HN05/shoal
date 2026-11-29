use super::overlap;

fn paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

#[test]
fn a_file_and_a_directory_of_its_name_overlap() {
    assert!(overlap(&paths(&["foo"]), &paths(&["foo/bar"])));
    assert!(overlap(&paths(&["a/b/c"]), &paths(&["a/b"])));
}

#[test]
fn files_of_a_shared_directory_alone_do_not_overlap() {
    assert!(!overlap(
        &paths(&["src/a.rs"]),
        &paths(&["src/b.rs", "srcs/a.rs"])
    ));
}
