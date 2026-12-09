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
