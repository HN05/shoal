use crate::hub_moves::arrivals::*;

fn ticket(name: &str) -> MoveTicket {
    MoveTicket::from(name)
}

#[test]
fn a_space_a_running_import_claimed_opens_once_from_its_machine() {
    let arrivals = Arrivals::default();
    let _expected = arrivals.expect(&ticket("move-1"), "laptop");
    let space = SpaceId::from("space-1");

    arrivals.claimed(&ticket("move-1"), &space);

    assert_eq!(arrivals.opened(&space).as_deref(), Some("laptop"));
    assert_eq!(arrivals.opened(&space), None);
}

#[test]
fn a_claim_of_a_ticket_no_import_here_expects_arrives_from_nowhere() {
    let arrivals = Arrivals::default();
    let _expected = arrivals.expect(&ticket("move-1"), "laptop");
    let space = SpaceId::from("space-1");

    arrivals.claimed(&ticket("move-2"), &space);

    assert_eq!(arrivals.opened(&space), None);
}

#[test]
fn a_space_left_unopened_when_its_import_ends_arrives_from_nowhere() {
    let arrivals = Arrivals::default();
    let space = SpaceId::from("space-1");
    let expected = arrivals.expect(&ticket("move-1"), "laptop");
    arrivals.claimed(&ticket("move-1"), &space);

    drop(expected);

    assert_eq!(arrivals.opened(&space), None);
}
