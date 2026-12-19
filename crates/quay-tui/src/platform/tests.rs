use quay_core::effects::TerminalTarget;

use super::showing;

#[test]
fn an_agent_s_terminal_shows_by_attaching_to_its_space() {
    let target = TerminalTarget::Agent { space: "w1".into() };
    assert_eq!(showing(&target), ["attach", "w1"]);
}

#[test]
fn a_demo_shows_by_its_name_in_its_space() {
    let target = TerminalTarget::Demo {
        space: "w1".into(),
        name: "web".to_owned(),
    };
    assert_eq!(
        showing(&target),
        ["demo", "open", "web", "--workspace", "w1"]
    );
}
