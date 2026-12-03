use super::unended_message;
use anyhow::anyhow;

#[test]
fn an_agent_that_waited_for_its_turn_hears_when_its_space_did_not_end_here() {
    let failed = Err(anyhow!("the workspace changed"));
    let told = unended_message(&failed, true).unwrap();
    assert!(told.contains("the workspace changed"), "{told}");
    assert_eq!(unended_message(&failed, false), None);
}
