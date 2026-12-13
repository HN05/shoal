use super::*;

fn settings() -> Effective {
    let text = "[agents.profiles.mock]\ncommand = ['mock-acp']\ntransport = 'acp'\n";
    crate::config::Config::from_toml(text)
        .unwrap()
        .resolve(&Default::default())
        .unwrap()
}

fn running(space: &str, agent: &str, origin: Option<crate::sessions::Origin>) -> RunningAgent {
    RunningAgent {
        execution: format!("e-{space}").into(),
        space_id: space.into(),
        agent: Some(agent.into()),
        restorable: true,
        state: None,
        interrupted: false,
        origin,
        stopped: None,
        restarted_from: Vec::new(),
    }
}

#[test]
fn a_space_whose_agent_runs_over_acp_has_a_session_to_attach() {
    let agents = [
        running("acp", "mock", None),
        running("plain", "claude", None),
    ];
    let settings = HashMap::from([
        (SpaceId::from("acp"), settings()),
        (SpaceId::from("plain"), settings()),
    ]);

    let spaces = served_over_acp(&agents, &settings);

    assert_eq!(spaces, HashSet::from([SpaceId::from("acp")]));
}

#[test]
fn a_space_whose_settings_are_unread_has_no_acp_session() {
    let agents = [running("acp", "mock", None)];

    let spaces = served_over_acp(&agents, &HashMap::new());

    assert_eq!(spaces, HashSet::new());
}
