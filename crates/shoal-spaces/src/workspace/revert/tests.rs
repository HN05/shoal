use super::*;

#[test]
fn a_committed_revert_succeeds() {
    outcome(Reverted::Committed).unwrap();
}

#[test]
fn a_conflicting_revert_names_the_files_the_base_changed() {
    let paths = vec!["src/a.rs".into(), "README.md".into()];
    let error = outcome(Reverted::Conflicts(paths)).unwrap_err();
    assert!(
        error.to_string().ends_with("src/a.rs, README.md"),
        "{error}"
    );
}

fn profiles() -> Profiles {
    let text = "[machine.git_profiles.bot]\nuser.name = 'Bot'\nuser.email = 'bot@example.com'\n";
    crate::config::Config::from_toml(text)
        .unwrap()
        .machine
        .git_profiles
}

#[test]
fn the_agent_profile_gives_the_revert_its_identity() {
    let settings = profile_settings(&profiles(), Some("bot")).unwrap();
    assert_eq!(
        settings,
        [
            ("user.email".to_owned(), "bot@example.com".to_owned()),
            ("user.name".to_owned(), "Bot".to_owned()),
        ]
    );
    assert_eq!(profile_settings(&profiles(), None).unwrap(), []);
}

#[test]
fn an_undefined_agent_profile_refuses_the_revert() {
    let error = profile_settings(&profiles(), Some("missing")).unwrap_err();
    assert!(
        format!("{error:#}").contains("agent.git_profile missing"),
        "{error:#}"
    );
}
