use super::*;

fn opening(value: Opening) -> Permission<Opening> {
    Permission {
        value,
        from: PermissionSource::Parent,
    }
}

#[test]
fn an_opening_of_deny_refuses_the_action_citing_where_it_comes_from() {
    let refused = opening(Opening::Deny)
        .opening(PermissionKey::PrOpen, "open PRs")
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("cannot open PRs")
            && refused.contains("pr_open")
            && refused.contains("the space above it"),
        "{refused}"
    );
}

#[test]
fn an_opening_wider_than_deny_says_how_the_action_happens() {
    for value in [Opening::Propose, Opening::Gate, Opening::Direct] {
        let held = opening(value).opening(PermissionKey::Merge, "merge");
        assert_eq!(held.unwrap(), value);
    }
}

#[test]
fn the_system_mode_denies_every_key_whatever_its_values() {
    let held = Permissions::of_mode(PermissionsConfig::SYSTEM);
    for key in PermissionKey::ALL {
        assert_eq!(held.acting(*key), Acting::Deny, "{}", held.cited(*key));
    }
}
