use std::collections::BTreeMap;

use shoal_protocol::config::permissions::PermissionsConfig;

use super::{assigned, narrowing_keys};

/// A narrowing that sets two keys.
fn given() -> PermissionsConfig {
    PermissionsConfig::assigned(&["push=propose".into(), "merge=gate".into()]).unwrap()
}

/// Narrowings as records keep them.
pub(super) fn narrowings() -> Vec<BTreeMap<String, String>> {
    let reaching = PermissionsConfig::assigned(&["control_any_space=propose".into()]).unwrap();
    [given(), reaching].iter().map(narrowing_keys).collect()
}

#[test]
fn a_narrowing_reads_back_from_its_keys_and_none_narrows_nothing() {
    assert_eq!(assigned(narrowing_keys(&given())).unwrap(), given());
    let none = narrowing_keys(&PermissionsConfig::default());
    assert!(none.is_empty());
    assert_eq!(assigned(none).unwrap(), PermissionsConfig::default());
}
