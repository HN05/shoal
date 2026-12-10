use super::*;

pub(super) const WORKSPACE: AgentWorkspace = AgentWorkspace {
    name: "fix-login",
    branch: Some("fix-login-redirect"),
};

#[test]
fn prompt_wakes_follow_how_each_integration_wakes() {
    assert_eq!(
        prompt_wake(IntegrationKind::Codex),
        Some(PromptWake::Always)
    );
    assert_eq!(
        prompt_wake(IntegrationKind::Claude),
        Some(PromptWake::WhenHookCannot)
    );
    assert_eq!(prompt_wake(IntegrationKind::None), None);
}

#[test]
fn an_acp_agent_receives_its_updates_as_prompts_outside_any_terminal() {
    let layers = crate::config::repo::ConfigLayers::default();
    let settings = crate::config::Config::default().resolve(&layers).unwrap();
    let env = crate::env::Environment::default();
    let delivered = |kind| delivery(integration(kind), &settings, &env);
    assert_eq!(
        delivered(IntegrationKind::Acp),
        templates::Delivery::Prompted
    );
    assert_eq!(
        delivered(IntegrationKind::Codex),
        templates::Delivery::Watched
    );
    assert_eq!(
        delivered(IntegrationKind::Claude),
        templates::Delivery::Pushed
    );
}
