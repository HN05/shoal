use super::*;

fn checks() -> BTreeMap<String, String> {
    BTreeMap::from([("test".into(), "unit".into())])
}

#[test]
fn only_a_configured_command_run_in_full_attests_its_check() {
    let checks = checks();
    let named = |name: &str| CommandKey::Named(name.into());
    let direct = Pushes::Direct;
    assert_eq!(
        attested_check(&checks, &named("test"), false, direct),
        Some("unit")
    );
    assert_eq!(attested_check(&checks, &named("test"), true, direct), None);
    assert_eq!(attested_check(&checks, &named("lint"), false, direct), None);
    let argv = CommandKey::Argv(vec!["test".into()]);
    assert_eq!(attested_check(&checks, &argv, false, direct), None);
}

#[test]
fn only_a_caller_that_may_push_attests() {
    let (checks, test) = (checks(), CommandKey::Named("test".into()));
    let attests = |push| attested_check(&checks, &test, false, push).is_some();
    assert!(attests(Pushes::Direct));
    assert!(attests(Pushes::Propose));
    // The machine's own work, such as a CI job's step, may not push.
    assert!(!attests(Pushes::Deny));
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
