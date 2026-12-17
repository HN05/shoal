use shoal_protocol::config::permissions::PermissionsConfig;

use super::*;

fn acting(mode: PermissionsConfig) -> Result<Acting> {
    labels_acting(&Permissions::of_mode(mode))
}

#[test]
fn modes_propose_label_changes_but_orchestrate_makes_them_and_system_is_refused() {
    assert_eq!(
        acting(PermissionsConfig::KEY_DEFAULTS).unwrap(),
        Acting::Propose
    );
    assert_eq!(
        acting(PermissionsConfig::REVIEWING).unwrap(),
        Acting::Propose
    );
    assert_eq!(
        acting(PermissionsConfig::ORCHESTRATING).unwrap(),
        Acting::Direct
    );
    assert_eq!(acting(PermissionsConfig::ROOT).unwrap(), Acting::Direct);
    let refused = acting(PermissionsConfig::SYSTEM).unwrap_err().to_string();
    assert!(
        refused.contains("labels permission is \"deny\""),
        "{refused}"
    );
}
