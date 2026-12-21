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

fn configured(definition: &[&str], forwarded: bool) -> Configured {
    Configured {
        definition: definition.iter().map(|&word| word.to_owned()).collect(),
        forwarded_arguments: forwarded,
    }
}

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

fn on(path: &str, commit: &str) -> anyhow::Result<AttestedCommit> {
    let forge = ForgeRepo::parse(&format!("https://forge.example/{path}.git"))?;
    Ok(AttestedCommit::new(&forge, &CommitId::from(commit)))
}

fn attestation(check: &str, description: &str) -> CommitStatus {
    CommitStatus {
        context: attestation_context(check),
        state: StatusState::Success,
        description: description.into(),
        target_url: None,
    }
}

#[test]
fn attested_statuses_keep_the_latest_of_each_check_of_the_most_recent_commits() -> anyhow::Result<()>
{
    let attested = AttestedStatuses::default();
    let first = on("team/repo", "first")?;
    attested.record(first.clone(), attestation("unit", "shoal run test passed"));
    let latest = attestation("unit", "shoal run unit passed");
    attested.record(first.clone(), latest.clone());
    let lint = attestation("lint", "shoal run lint passed");
    attested.record(first.clone(), lint.clone());
    assert_eq!(attested.of(&first), [latest, lint]);
    assert_eq!(attested.of(&on("other/repo", "first")?), []);
    for commit in 0..REMEMBERED_ATTESTATIONS {
        let commit = on("team/repo", &commit.to_string())?;
        attested.record(commit, attestation("unit", "shoal run test passed"));
    }
    assert_eq!(attested.of(&first), []);
    assert_eq!(attested.of(&on("team/repo", "0")?).len(), 1);
    Ok(())
}
