use super::test_support::manifest_dir;

#[test]
fn the_committed_generated_files_match_the_source() {
    let root = manifest_dir().join("../..");

    let report = super::check(&root).unwrap();

    assert!(report.is_none(), "{}", report.unwrap_or_default());
}
