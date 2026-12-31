use super::*;

pub(super) const WITH_WORKTREE: AgentSpace = AgentSpace {
    name: "fix-login",
    worktree: Some(AgentWorktree {
        branch: Some("fix-login-redirect"),
    }),
};

pub(super) const WITHOUT_WORKTREE: AgentSpace = AgentSpace {
    name: "talk",
    worktree: None,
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
    let delivered = |kind| delivery(integration(kind), TypedPrompts::Unavailable);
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

#[test]
fn an_agent_woken_by_prompts_gets_updates_pushed_where_shoal_types_them() {
    let codex = integration(IntegrationKind::Codex);
    assert_eq!(
        delivery(codex, TypedPrompts::Available),
        templates::Delivery::Pushed
    );
}

#[test]
fn leading_words_stop_at_the_first_option_and_leave_its_value() {
    let mut args = Vec::from(["Check", "the queue", "--model", "test-model"].map(String::from));
    assert_eq!(
        take_leading_words(&mut args).as_deref(),
        Some("Check the queue")
    );
    assert_eq!(args, ["--model", "test-model"]);
}

#[test]
fn arguments_that_start_with_an_option_lead_with_no_words() {
    let mut args = vec!["-c".into(), "profile='work'".into()];
    assert_eq!(take_leading_words(&mut args), None);
    assert_eq!(args, ["-c", "profile='work'"]);
}

#[test]
fn only_agents_shoal_can_prompt_take_waiting_alerts_as_their_first_prompt() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let takes = |name: &str| takes_waiting_alerts_first(&settings, &name.into());
    assert!(takes("claude"));
    assert!(takes("codex"));
    assert!(takes("opencode"));
    assert!(!takes("happy-claude"));
    assert!(!takes("my-tool"));
}
