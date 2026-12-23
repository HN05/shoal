use super::*;

#[test]
fn the_search_starts_at_the_offset_and_wraps_below_it() {
    assert_eq!(free_port_from(5, |_| true), 20_005);
    assert_eq!(free_port_from(5, |port| port != 20_005), 20_006);
    assert_eq!(free_port_from(5, |port| port < 20_005), 20_000);
}

#[test]
fn every_offset_stays_below_the_ephemeral_range() {
    assert_eq!(free_port_from(9_999, |_| true), 29_999);
    let port = free_port(|_| true);
    assert!(BELOW_EPHEMERAL.contains(&port), "{port}");
}

#[test]
fn the_next_search_starts_after_the_last_port_and_wraps() {
    assert_eq!(offset_after(20_005), 6);
    assert_eq!(offset_after(29_999), 0);
}

#[test]
fn a_port_no_test_bound_yet_is_handed_out_once() {
    let first = free_port(|_| true);
    let second = free_port(|_| true);
    assert_ne!(first, second);
}
