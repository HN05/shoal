use super::*;
use shoal_core::named_commands::CommandEntry;

fn checks() -> BTreeMap<String, String> {
    BTreeMap::from([("test".into(), "unit".into())])
}

fn commands() -> CommandEntries {
    CommandEntries::from([(
        "test".into(),
        CommandEntry::new(vec!["cargo".into(), "test".into()]),
    )])
}

/// A run of the configured `test`, as `definition`, with `forwarded`
/// arguments after it.
fn configured(definition: &[&str], forwarded: bool) -> Configured {
    Configured {
        definition: definition.iter().map(|&word| word.to_owned()).collect(),
        forwarded_arguments: forwarded,
    }
}

/// The check a run of `command`, as `configured`, attests for a caller
/// whose push permission is `push`.
fn check(command: &CommandKey, configured: Option<&Configured>, push: Pushes) -> Option<String> {
    let (checks, commands) = (checks(), commands());
    let run = AttestedRun {
        command,
        configured,
    };
    attested_check(&checks, &commands, &run, push).map(str::to_owned)
}

#[test]
fn only_a_configured_command_run_in_full_attests_its_check() {
    let test = CommandKey::Named("test".into());
    let full = configured(&["cargo", "test"], false);
    let direct = Pushes::Direct;
    assert_eq!(check(&test, Some(&full), direct).as_deref(), Some("unit"));
    let narrowed = configured(&["cargo", "test"], true);
    assert_eq!(check(&test, Some(&narrowed), direct), None);
    assert_eq!(check(&test, None, direct), None);
    let lint = CommandKey::Named("lint".into());
    assert_eq!(check(&lint, Some(&full), direct), None);
    let argv = CommandKey::Argv(vec!["test".into()]);
    assert_eq!(check(&argv, Some(&full), direct), None);
}

#[test]
fn a_run_of_another_definition_than_the_config_s_attests_nothing() {
    // The run read `test` before a commit redefined it.
    let test = CommandKey::Named("test".into());
    let earlier = configured(&["cargo", "test", "--lib"], false);
    assert_eq!(check(&test, Some(&earlier), Pushes::Direct), None);
}

#[test]
fn only_a_caller_that_may_push_attests() {
    let test = CommandKey::Named("test".into());
    let full = configured(&["cargo", "test"], false);
    let attests = |push| check(&test, Some(&full), push).is_some();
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
