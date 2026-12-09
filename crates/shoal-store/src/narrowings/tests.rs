use std::collections::BTreeMap;

use rusqlite::Connection;
use shoal_protocol::config::permissions::PermissionsConfig;

use super::{narrowing, narrowing_column};

/// A narrowing that sets two keys.
fn given() -> PermissionsConfig {
    PermissionsConfig::assigned(&["push=propose".into(), "merge=gate".into()]).unwrap()
}

/// Narrowings as rows keep them, as their column writes them.
pub(super) fn narrowings() -> Vec<BTreeMap<String, String>> {
    let reaching = PermissionsConfig::assigned(&["control_any_space=propose".into()]).unwrap();
    [given(), reaching]
        .iter()
        .map(|narrowing| narrowing_column(narrowing).unwrap().into_inner())
        .collect()
}

#[test]
fn a_narrowing_reads_back_from_its_column_and_none_narrows_nothing() {
    let db = Connection::open_in_memory().unwrap();
    let read = |column| {
        db.query_row("SELECT ?1 AS narrowing", [column], |row| {
            narrowing(row, "narrowing")
        })
        .unwrap()
    };
    assert_eq!(read(narrowing_column(&given())), given());
    assert!(narrowing_column(&PermissionsConfig::default()).is_none());
    assert_eq!(read(None), PermissionsConfig::default());
}
