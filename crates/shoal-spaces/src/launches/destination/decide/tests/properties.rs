//! Rules the destination decision keeps for every set of facts.
use proptest::{collection::vec, option, prelude::*, test_runner::TestRunner};
use shoal_core::test_support::properties::config;
use shoal_protocol::hub::Member;

use super::super::{Destination, Facts, Located, Machine, destination};

/// This machine, two connected machines and one that is not.
fn machine() -> impl Strategy<Value = Machine> {
    prop_oneof![
        Just(Machine::Here),
        Just(elsewhere("desk", true)),
        Just(elsewhere("laptop", true)),
        Just(elsewhere("away", false)),
    ]
}

fn elsewhere(name: &str, connected: bool) -> Machine {
    let mut member = Member::unlisted(name.into());
    member.connected = connected;
    Machine::Elsewhere(Box::new(member))
}

fn located() -> impl Strategy<Value = Located> {
    (0..20u32, machine(), any::<bool>()).prop_map(|(space, machine, reached)| Located {
        space: space.to_string(),
        machine,
        reached,
    })
}

fn facts() -> impl Strategy<Value = Facts> {
    let needs = option::of(Just("--path"));
    (
        option::of(machine()),
        needs,
        option::of(located()),
        option::of(located()),
        vec(located(), 0..4),
        vec(located(), 0..3),
    )
        .prop_map(
            |(named, needs_here, in_workspace, reopened, blockers, reads)| Facts {
                named,
                needs_here,
                in_workspace,
                reopened,
                blockers,
                reads,
            },
        )
}

/// The outcome as a reader of the start sees it: where it goes, or the
/// refusal's text.
fn outcome(facts: &Facts) -> String {
    match destination(facts) {
        Ok(Destination::Fixed(Machine::Here)) => "here".to_owned(),
        Ok(Destination::Fixed(Machine::Elsewhere(machine))) => machine.name,
        Ok(Destination::Placed) => "placed".to_owned(),
        Err(error) => format!("{error:#}"),
    }
}

/// The facts without the spaces the caller's scope does not reach.
fn reached_only(facts: &Facts) -> Facts {
    let reached = |located: &Located| located.reached.then(|| located.clone());
    Facts {
        named: facts.named.clone(),
        needs_here: facts.needs_here,
        in_workspace: facts.in_workspace.as_ref().and_then(reached),
        reopened: facts.reopened.as_ref().and_then(reached),
        blockers: facts.blockers.iter().filter_map(reached).collect(),
        reads: facts.reads.iter().filter_map(reached).collect(),
    }
}

/// The machines the reached facts point to, by name.
fn pointed(facts: &Facts) -> Vec<String> {
    let name = |machine: &Machine| match machine {
        Machine::Here => "here".to_owned(),
        Machine::Elsewhere(machine) => machine.name.clone(),
    };
    let facts = reached_only(facts);
    let here = facts.needs_here.map(|_| Machine::Here);
    let located = (facts.in_workspace.iter())
        .chain(&facts.reopened)
        .chain(&facts.blockers)
        .chain(&facts.reads)
        .map(|located| located.machine.clone());
    let mut names: Vec<String> = (facts.named.iter().cloned())
        .chain(here)
        .chain(located)
        .map(|machine| name(&machine))
        .collect();
    names.dedup();
    names.sort();
    names.dedup();
    names
}

#[test]
fn spaces_outside_the_callers_scope_never_change_where_a_start_goes() {
    TestRunner::new(config())
        .run(&facts(), |facts| {
            prop_assert_eq!(outcome(&facts), outcome(&reached_only(&facts)));
            Ok(())
        })
        .unwrap();
}

#[test]
fn facts_on_one_connected_machine_fix_it_and_facts_on_several_refuse_the_start() {
    TestRunner::new(config())
        .run(&facts(), |facts| {
            let pointed = pointed(&facts);
            let outcome = outcome(&facts);
            match pointed.as_slice() {
                [] => prop_assert_eq!(outcome, "placed"),
                [one] if one == "away" => {
                    prop_assert!(outcome.contains("not connected"), "{}", outcome)
                }
                [one] => prop_assert_eq!(&outcome, one),
                _ => prop_assert!(outcome.contains("cannot go to one machine"), "{}", outcome),
            }
            Ok(())
        })
        .unwrap();
}
