use super::*;

fn settings(text: &str) -> Effective {
    (crate::config::Config::from_toml(text).unwrap())
        .resolve(&Default::default())
        .unwrap()
}

#[test]
fn a_fresh_start_needs_the_agents_mode_and_programs() {
    let settings = settings(
        "[agents.profiles.shell]\ncommand = ['sh']\n[agents.profiles.gone]\ncommand = ['shoal-test-missing-program']\n",
    );
    let launchable = |agent: &TrackedAgent| ensure_launchable(&settings, None, agent);
    let shell = TrackedAgent::named("shell");
    launchable(&shell).unwrap();
    let missing = launchable(&TrackedAgent::named("gone")).unwrap_err();
    assert!(
        missing.to_string().contains("shoal-test-missing-program"),
        "{missing}"
    );
    let removed_mode = TrackedAgent {
        mode: "removed".into(),
        ..shell
    };
    assert!(launchable(&removed_mode).is_err());
}

#[test]
fn a_configured_resume_command_takes_a_prompt_only_where_it_says_so() {
    let settings = settings(
        "[agents.profiles.without]\ncommand = ['sh']\nresume_command = ['sh', '{session}']\n\
         [agents.profiles.with]\ncommand = ['sh']\nresume_command = ['sh', '{session}', '{prompt}']\n",
    );
    let takes = |agent: &str| ensure_takes_prompt(&settings, &agent.into());
    takes("claude").unwrap();
    takes("with").unwrap();
    let refused = takes("without").unwrap_err().to_string();
    assert!(refused.contains("--fresh"), "{refused}");
}
