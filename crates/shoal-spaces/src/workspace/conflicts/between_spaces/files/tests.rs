use super::overlap;
use crate::git::conflicts::ChangedPaths;

fn changed(paths: &[&str]) -> ChangedPaths {
    ChangedPaths {
        paths: paths.iter().map(|path| path.to_string()).collect(),
        deleted: Vec::new(),
    }
}

#[test]
fn a_file_and_a_directory_of_its_name_overlap() {
    assert!(overlap(&changed(&["foo"]), &changed(&["foo/bar"])));
    assert!(overlap(&changed(&["a/b/c"]), &changed(&["a/b"])));
}

#[test]
fn files_of_a_shared_directory_alone_do_not_overlap() {
    assert!(!overlap(
        &changed(&["src/a.rs"]),
        &changed(&["src/b.rs", "srcs/a.rs"])
    ));
}

#[test]
fn a_file_in_a_directory_the_other_side_deleted_from_overlaps() {
    let mut renamed = changed(&["old/a", "new/a"]);
    renamed.deleted.push("old/a".into());
    assert!(overlap(&renamed, &changed(&["old/b"])));
    assert!(overlap(&changed(&["old/b"]), &renamed));
}

#[test]
fn a_file_in_a_directory_above_one_the_other_side_deleted_from_overlaps() {
    let mut renamed = changed(&["old/sub/a", "new/sub/a"]);
    renamed.deleted.push("old/sub/a".into());
    assert!(overlap(&renamed, &changed(&["old/b"])));
}
