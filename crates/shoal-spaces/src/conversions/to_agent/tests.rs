use super::*;

fn worker() -> ModeName {
    ModeName::DEFAULT
}

fn chat() -> ModeName {
    crate::model::chat_mode()
}

fn converted(
    from: Option<&str>,
    agent: Option<&str>,
    mode: Option<ModeName>,
) -> Result<(String, ModeName, Option<Continues>)> {
    let from = from.map(Agent::from);
    let target = target(
        "talk",
        (from.as_ref(), chat()),
        (agent.map(Agent::from), mode),
    )?;
    Ok((target.agent.to_string(), target.mode, target.continues))
}

#[test]
fn another_mode_keeps_the_agent_which_goes_on_from_its_session() {
    let leaves = || Some(Continues::Leaves(chat()));
    let expected = ("claude".to_owned(), worker(), leaves());
    let mode = Some(worker());
    assert_eq!(
        converted(Some("claude"), None, mode.clone()).unwrap(),
        expected
    );
    assert_eq!(
        converted(Some("claude"), Some("claude"), mode).unwrap(),
        expected
    );
}

#[test]
fn another_tool_takes_over_in_the_mode_given_or_the_space_s() {
    let codex = |mode| ("codex".to_owned(), mode, None);
    assert_eq!(
        converted(Some("claude"), Some("codex"), None).unwrap(),
        codex(chat())
    );
    assert_eq!(
        converted(Some("claude"), Some("codex"), Some(worker())).unwrap(),
        codex(worker())
    );
    assert_eq!(converted(None, Some("codex"), None).unwrap(), codex(chat()));
}

#[test]
fn a_conversion_that_changes_nothing_or_finds_no_agent_is_refused() {
    let refused = |from, agent, mode| converted(from, agent, mode).unwrap_err().to_string();
    for (agent, mode) in [
        (Some("claude"), None),
        (None, Some(chat())),
        (Some("claude"), Some(chat())),
    ] {
        let refusal = refused(Some("claude"), agent, mode);
        assert!(
            refusal.contains("claude in the chat mode already"),
            "{refusal}"
        );
    }
    let refusal = refused(None, None, Some(worker()));
    assert!(refusal.contains("--agent"), "{refusal}");
}
