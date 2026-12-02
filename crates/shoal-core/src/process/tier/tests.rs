use super::*;

#[test]
fn the_daemon_and_the_agents_outweigh_the_work() {
    assert!(weight(Tier::Daemon) > weight(Tier::Work));
    assert!(weight(Tier::Agent) > weight(Tier::Work));
}
