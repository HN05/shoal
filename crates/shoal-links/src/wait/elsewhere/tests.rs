use super::*;

fn deliveries(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_sweep_that_resends_the_same_updates_resends_them_under_the_same_id() {
    let space = SpaceId::from("child");
    let first = activity_delivery(&space, &deliveries(&["poll-1", "poll-2", "poll-1"]));
    let again = activity_delivery(&space, &deliveries(&["poll-2", "poll-1"]));
    assert_eq!(again, first);
}

#[test]
fn other_updates_or_another_space_pass_up_under_another_id() {
    let space = SpaceId::from("child");
    let first = activity_delivery(&space, &deliveries(&["poll-1"]));
    let more = activity_delivery(&space, &deliveries(&["poll-1", "poll-2"]));
    let other = activity_delivery(&SpaceId::from("sibling"), &deliveries(&["poll-1"]));
    assert_ne!(more, first);
    assert_ne!(other, first);
}
