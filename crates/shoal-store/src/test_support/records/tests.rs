use std::collections::BTreeSet;

use super::KindFiles;

fn kinds(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The files of kinds `a` and `b`, all present, but with `sampled` as the
/// kinds that have a migration sample.
fn files(sampled: &[&str]) -> KindFiles {
    KindFiles {
        listed: kinds(&["a", "b"]),
        pinned: kinds(&["a", "b"]),
        schemas: kinds(&["a", "b"]),
        sampled: kinds(sampled),
    }
}

#[test]
fn a_kind_with_every_file_has_no_problem() {
    assert_eq!(files(&["a", "b"]).problems(), Vec::<String>::new());
}

#[test]
fn a_pinned_kind_without_a_migration_sample_is_a_problem() {
    let problems = files(&["a"]).problems();
    assert_eq!(problems, ["kinds pinned without a migration sample: b"]);
}
