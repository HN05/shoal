use super::*;
use shoal_protocol::launches::PooledSpace;

fn refused(launch: &Launch, limit: MachineLimit, weight: Weight) -> bool {
    ensure_admits(launch, limit, weight).is_err()
}

#[test]
fn a_heavy_start_is_refused_where_the_machine_admits_no_heavy_agent() {
    let launch = Launch::default();
    assert!(refused(&launch, MachineLimit::Fixed(0), Weight::Heavy));
    assert!(!refused(&launch, MachineLimit::Fixed(0), Weight::Light));
    assert!(!refused(&launch, MachineLimit::Fixed(1), Weight::Heavy));
    assert!(!refused(&launch, MachineLimit::Dynamic, Weight::Heavy));
}

#[test]
fn a_heavy_start_that_never_waits_here_passes() {
    let now = Launch {
        now: true,
        ..Launch::default()
    };
    assert!(!refused(&now, MachineLimit::Fixed(0), Weight::Heavy));
    let pooled = Launch {
        pooled: Some(PooledSpace {
            edits: Box::default(),
            id: "space-7".to_owned().into(),
            number: 7.into(),
        }),
        ..Launch::default()
    };
    assert!(!refused(&pooled, MachineLimit::Fixed(0), Weight::Heavy));
}
