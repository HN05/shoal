use shoal_protocol::hub::Member;

use super::{Chosen, Holder, machine_for_blockers, reopen_refusal};

/// The connected machine `name`.
fn machine(name: &str) -> Member {
    let mut member = Member::unlisted(name.into());
    member.connected = true;
    member
}

fn on(machine: &Member) -> Holder {
    Holder::Elsewhere(Box::new(machine.clone()))
}

fn held(holders: Vec<(&str, Holder)>) -> Vec<(String, Holder)> {
    (holders.into_iter())
        .map(|(named, holder)| (named.to_owned(), holder))
        .collect()
}

fn going(chosen: &Chosen, held: &[(String, Holder)]) -> Option<String> {
    let machine = machine_for_blockers(chosen, held).expect("goes");
    machine.map(|machine| machine.name)
}

fn refused(chosen: &Chosen, held: &[(String, Holder)]) -> String {
    let error = machine_for_blockers(chosen, held).expect_err("refused");
    format!("{error:#}")
}

#[test]
fn a_start_placement_chooses_for_goes_where_its_blocking_spaces_run() {
    let desk = machine("desk");
    let both = held(vec![("s1", on(&desk)), ("s2", on(&desk))]);
    assert_eq!(going(&Chosen::Open, &both), Some("desk".into()));
}

#[test]
fn a_start_stays_as_chosen_while_no_blocking_space_runs_elsewhere() {
    let here = held(vec![("s1", Holder::Here)]);
    for chosen in [Chosen::Open, Chosen::Here] {
        assert_eq!(going(&chosen, &here), None);
    }
    assert_eq!(going(&Chosen::Open, &[]), None);
}

#[test]
fn a_start_on_the_machine_of_its_blocking_spaces_goes_as_named() {
    let desk = machine("desk");
    let blocking = held(vec![("s1", on(&desk))]);
    assert_eq!(going(&Chosen::Machine(Box::new(desk)), &blocking), None);
}

#[test]
fn a_start_that_cannot_go_where_its_blocking_spaces_run_names_that_machine() {
    let desk = machine("desk");
    let blocking = held(vec![("s1", on(&desk))]);
    for chosen in [Chosen::Here, Chosen::Machine(Box::new(machine("laptop")))] {
        let refused = refused(&chosen, &blocking);
        assert!(refused.contains("s1 runs on machine desk"), "{refused}");
        assert!(refused.ends_with("with --machine desk"), "{refused}");
    }
}

#[test]
fn a_start_waits_to_follow_its_blocking_spaces_to_a_machine_that_connects() {
    let mut desk = machine("desk");
    desk.connected = false;
    let blocking = held(vec![("s1", on(&desk))]);
    let refused = refused(&Chosen::Open, &blocking);
    assert!(
        refused.ends_with("with --machine desk once it connects"),
        "{refused}"
    );
}

#[test]
fn a_start_whose_blocking_spaces_run_on_several_machines_is_refused() {
    let (desk, server) = (machine("desk"), machine("server"));
    let split = [
        held(vec![("s1", on(&desk)), ("s2", Holder::Here)]),
        held(vec![("s1", on(&desk)), ("s2", on(&server))]),
    ];
    for blocking in split {
        let refused = refused(&Chosen::Open, &blocking);
        assert!(refused.contains("s1 runs on machine desk"), "{refused}");
        assert!(!refused.contains("--machine"), "{refused}");
    }
}

#[test]
fn a_start_into_a_workspace_here_is_refused_without_a_machine_to_start_on() {
    let blocking = held(vec![("s1", on(&machine("desk")))]);
    let refused = reopen_refusal(&blocking);
    assert!(refused.contains("s1 runs on machine desk"), "{refused}");
    assert!(!refused.contains("--machine"), "{refused}");
}
