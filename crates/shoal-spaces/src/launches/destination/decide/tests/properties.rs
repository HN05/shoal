use proptest::{collection::vec, option, prelude::*, test_runner::TestRunner};
use shoal_core::test_support::properties::config;
use shoal_protocol::hub::Member;

use super::super::{Destination, Facts, Located, LocatedWorktree, Machine, destination};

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
    located_on(machine())
}

fn located_on(machine: impl Strategy<Value = Machine>) -> impl Strategy<Value = Located> {
    (0..20u32, machine, any::<bool>()).prop_map(|(space, machine, reached)| Located {
        space: space.to_string(),
        machine,
        reached,
    })
}

fn copied() -> impl Strategy<Value = Located> {
    located_on(prop_oneof![machine(), Just(Machine::Pool)])
}

fn worktree() -> impl Strategy<Value = LocatedWorktree> {
    (1..20u32, machine()).prop_map(|(number, machine)| LocatedWorktree {
        worktree: format!("w{number}"),
        machine,
    })
}

fn facts() -> impl Strategy<Value = Facts> {
    let needs = option::of(Just("--path"));
    (
        option::of(machine()),
        needs,
        option::of(located()),
        option::of(located()),
        option::of(copied()),
        vec(located(), 0..3),
        vec(worktree(), 0..3),
        option::of(worktree()),
    )
        .prop_map(
            |(
                named,
                needs_here,
                in_workspace,
                reopened,
                copied,
                reads,
                read_worktrees,
                written,
            )| Facts {
                named,
                needs_here,
                in_workspace,
                reopened,
                copied,
                reads,
                read_worktrees,
                written,
            },
        )
}

fn outcome(facts: &Facts) -> String {
    match destination(facts) {
        Ok(Destination::Fixed(Machine::Here)) => "here".to_owned(),
        Ok(Destination::Fixed(Machine::Elsewhere(machine))) => machine.name,
        Ok(Destination::Fixed(Machine::Pool)) => "pool".to_owned(),
        Ok(Destination::Placed) => "placed".to_owned(),
        Err(error) => format!("{error:#}"),
    }
}

fn reached_only(facts: &Facts) -> Facts {
    let reached = |located: &Located| located.reached.then(|| located.clone());
    Facts {
        named: facts.named.clone(),
        needs_here: facts.needs_here,
        in_workspace: facts.in_workspace.as_ref().and_then(reached),
        reopened: facts.reopened.as_ref().and_then(reached),
        copied: facts.copied.as_ref().and_then(reached),
        reads: facts.reads.iter().filter_map(reached).collect(),
        read_worktrees: facts.read_worktrees.clone(),
        written: facts.written.clone(),
    }
}

fn pointed(facts: &Facts) -> Vec<String> {
    let name = |machine: &Machine| match machine {
        Machine::Here => "here".to_owned(),
        Machine::Elsewhere(machine) => machine.name.clone(),
        Machine::Pool => "pool".to_owned(),
    };
    let facts = reached_only(facts);
    let here = facts.needs_here.map(|_| Machine::Here);
    // The start carries the copy's files where `--machine` or the caller's
    // machine fixes it.
    let carried = facts.named.is_some() || facts.needs_here.is_some();
    let copied = facts.copied.iter().filter(|_| !carried);
    let located = (facts.in_workspace.iter())
        .chain(&facts.reopened)
        .chain(copied)
        .map(|located| located.machine.clone());
    let mut names: Vec<String> = (facts.named.iter().cloned())
        .chain(here)
        .chain(located)
        .map(|machine| name(&machine))
        .collect();
    // A start that runs elsewhere works in and reads replicas.
    if names.is_empty() {
        names.extend(facts.written.iter().map(|written| name(&written.machine)));
    }
    if names.is_empty() {
        let worktrees = facts.read_worktrees.iter().map(|read| &read.machine);
        let spaces = facts.reads.iter().map(|read| &read.machine);
        names = worktrees.chain(spaces).map(name).collect();
    }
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
