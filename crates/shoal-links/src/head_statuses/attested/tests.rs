use super::*;

fn checks() -> BTreeMap<String, String> {
    BTreeMap::from([("test".into(), "unit".into())])
}

#[test]
fn only_a_configured_command_run_in_full_attests_its_check() {
    let checks = checks();
    let named = |name: &str| CommandKey::Named(name.into());
    assert_eq!(attested_check(&checks, &named("test"), false), Some("unit"));
    assert_eq!(attested_check(&checks, &named("test"), true), None);
    assert_eq!(attested_check(&checks, &named("lint"), false), None);
    let argv = CommandKey::Argv(vec!["test".into()]);
    assert_eq!(attested_check(&checks, &argv, false), None);
}

fn attestable() -> Attestable {
    Attestable {
        workspace: "w".into(),
        command: "test".into(),
        check: "unit".into(),
        commit: "1111111".into(),
    }
}

#[test]
fn a_run_attests_only_at_the_commit_it_began_at_without_changes() {
    let attestable = attestable();
    assert!(still_attestable(&attestable, Some(&"1111111".into())));
    assert!(!still_attestable(&attestable, Some(&"2222222".into())));
    assert!(!still_attestable(&attestable, None));
}

#[test]
fn an_attestation_succeeds_under_its_check_s_context() {
    let status = attestation_status(&attestable());
    assert_eq!(
        (status.context.as_str(), status.state),
        ("shoal/attest/unit", StatusState::Success)
    );
    assert!(
        status.description.contains("shoal run test"),
        "{}",
        status.description
    );
}
