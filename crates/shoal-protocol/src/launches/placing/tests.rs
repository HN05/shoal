use super::*;

/// What the daemon placed joins what the launch's own flags asked.
#[test]
fn a_placing_keeps_the_launchs_own_flags() {
    let mut launch = Launch {
        now: true,
        needs_this_machine: true,
        ..Launch::default()
    };
    let placing = Placing {
        here: true,
        unplaceable: Some("no host".into()),
        ..Placing::default()
    };
    placing.apply(&mut launch);
    assert!(launch.now && launch.needs_this_machine && launch.here);
    assert_eq!(launch.unplaceable.as_deref(), Some("no host"));
}
