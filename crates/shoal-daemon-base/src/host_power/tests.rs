use super::*;

fn ignoring() -> Environment {
    [(TEST_IGNORE_HOST_POWER, "1")].into_iter().collect()
}

#[test]
fn a_debug_build_told_to_ignore_host_power_ignores_it() {
    assert_eq!(HostPower::inherited(&ignoring(), true), HostPower::Ignored);
}

#[test]
fn a_release_build_follows_host_power_whatever_it_inherited() {
    assert_eq!(
        HostPower::inherited(&ignoring(), false),
        HostPower::Followed
    );
}

#[test]
fn a_daemon_follows_host_power_unless_told_otherwise() {
    let inherited = Environment::default();
    assert_eq!(HostPower::inherited(&inherited, true), HostPower::Followed);
}
