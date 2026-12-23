use std::path::{Path, PathBuf};

use super::destination;

#[test]
fn a_copy_goes_where_its_directory_names_from_the_working_directory() {
    let working = Some(Path::new("/work"));
    let relative = destination(working, Some(PathBuf::from("out"))).unwrap();
    let absolute = destination(working, Some(PathBuf::from("/tmp/out"))).unwrap();
    let unnamed = destination(working, None).unwrap();

    assert_eq!(relative, Path::new("/work/out"));
    assert_eq!(absolute, Path::new("/tmp/out"));
    assert_eq!(unnamed, Path::new("/work"));
}

#[test]
fn a_client_without_a_working_directory_names_an_absolute_one() {
    let absolute = destination(None, Some(PathBuf::from("/tmp/out"))).unwrap();
    let relative = destination(None, Some(PathBuf::from("out"))).unwrap_err();
    let unnamed = destination(None, None).unwrap_err();

    assert_eq!(absolute, Path::new("/tmp/out"));
    assert!(relative.to_string().contains("absolute"), "{relative}");
    assert!(unnamed.to_string().contains("absolute"), "{unnamed}");
}
