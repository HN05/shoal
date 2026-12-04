use super::super::fixtures::open;
use super::*;

/// The caller picks among the installed agents; with none, as for a caller
/// that does not pick, the agent stays unnamed for the launch to resolve.
#[test]
fn without_a_default_the_agent_is_picked_or_left_to_the_launch() {
    let OpenChoice::Agent { options } = open(agent_choice(vec![Agent::from("claude")])) else {
        panic!("no agent choice");
    };
    assert_eq!(options, [Agent::from("claude")]);
    assert!(matches!(agent_choice(Vec::new()), Step::Settled(None)));
}
