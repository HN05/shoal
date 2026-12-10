use std::fs;

use super::*;

#[test]
fn a_path_names_its_file_in_the_checkout_whether_or_not_the_file_is_there() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    fs::create_dir_all(checkout.join("src")).unwrap();
    fs::write(checkout.join("src/kept.rs"), "kept\n").unwrap();
    let within = |path: &str| within_checkout(&checkout, &checkout.join(path));
    assert_eq!(within("src/kept.rs").unwrap(), "src/kept.rs");
    // A file a later commit removed, in a directory it removed too.
    assert_eq!(within("src/gone.rs").unwrap(), "src/gone.rs");
    assert_eq!(within("old/dir/gone.rs").unwrap(), "old/dir/gone.rs");
}

#[test]
fn a_path_outside_the_checkout_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let checkout = root.path().join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    fs::write(root.path().join("elsewhere.rs"), "elsewhere\n").unwrap();
    let outside = within_checkout(&checkout, &root.path().join("elsewhere.rs"));
    assert!(outside.is_err(), "{outside:?}");
    let escaping = within_checkout(&checkout, &checkout.join("gone/../../elsewhere.rs"));
    assert!(escaping.is_err(), "{escaping:?}");
}
