use shoal_protocol::hub::Member;

use super::{Destination, Facts, Located, LocatedWorktree, Machine, destination};

fn machine(name: &str, connected: bool) -> Machine {
    let mut member = Member::unlisted(name.into());
    member.connected = connected;
    Machine::Elsewhere(Box::new(member))
}

fn desk() -> Machine {
    machine("desk", true)
}

fn on(space: &str, machine: Machine) -> Located {
    Located {
        space: space.to_owned(),
        machine,
        reached: true,
    }
}

fn unreached(space: &str, machine: Machine) -> Located {
    Located {
        reached: false,
        ..on(space, machine)
    }
}

fn going(facts: Facts) -> String {
    match destination(&facts).expect("goes") {
        Destination::Fixed(Machine::Here) => "here".to_owned(),
        Destination::Fixed(Machine::Elsewhere(machine)) => machine.name,
        Destination::Fixed(Machine::Pool) => "pool".to_owned(),
        Destination::Placed => "placed".to_owned(),
    }
}

fn refused(facts: Facts) -> String {
    let error = destination(&facts).expect_err("refused");
    format!("{error:#}")
}

#[test]
fn a_start_without_a_fact_is_placed() {
    assert_eq!(going(Facts::default()), "placed");
}

#[test]
fn a_start_goes_to_the_machine_it_names() {
    let named = Facts {
        named: Some(desk()),
        ..Facts::default()
    };
    assert_eq!(going(named), "desk");
    let here = Facts {
        named: Some(Machine::Here),
        ..Facts::default()
    };
    assert_eq!(going(here), "here");
}

#[test]
fn a_start_that_needs_the_caller_s_machine_stays() {
    let facts = Facts {
        needs_here: Some("--here"),
        ..Facts::default()
    };
    assert_eq!(going(facts), "here");
}

#[test]
fn a_start_in_a_workspace_goes_to_its_machine() {
    let facts = Facts {
        in_workspace: Some(on("3", desk())),
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
}

#[test]
fn a_start_that_reopens_a_workspace_goes_to_its_machine() {
    let facts = Facts {
        reopened: Some(on("4", desk())),
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
}

#[test]
fn a_copy_goes_where_its_source_runs() {
    let facts = Facts {
        copied: Some(on("5", desk())),
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
    let pooled = Facts {
        copied: Some(on("5", Machine::Pool)),
        ..Facts::default()
    };
    assert_eq!(going(pooled), "pool");
}

#[test]
fn a_copy_goes_where_its_machine_is_named_or_needed_and_its_files_follow() {
    let named = Facts {
        named: Some(machine("laptop", true)),
        copied: Some(on("5", desk())),
        ..Facts::default()
    };
    assert_eq!(going(named), "laptop");
    let here = Facts {
        needs_here: Some("--here"),
        copied: Some(on("5", Machine::Pool)),
        ..Facts::default()
    };
    assert_eq!(going(here), "here");
}

#[test]
fn a_start_goes_where_the_worktrees_it_reads_are() {
    let facts = Facts {
        reads: vec![on("7", desk())],
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
    let refused = refused(Facts {
        reads: vec![on("7", desk()), on("8", Machine::Here)],
        ..Facts::default()
    });
    assert!(
        refused.contains("workspace 7 that --read names runs on machine desk")
            && refused.contains("workspace 8 that --read names runs on this machine"),
        "{refused}"
    );
}

#[test]
fn a_start_that_runs_elsewhere_reads_replicas_of_the_worktrees_it_reads() {
    let reads = || vec![on("5", desk()), on("6", Machine::Here)];
    let named = Facts {
        named: Some(machine("laptop", true)),
        reads: reads(),
        ..Facts::default()
    };
    assert_eq!(going(named), "laptop");
    let in_workspace = Facts {
        in_workspace: Some(on("7", machine("laptop", true))),
        reads: reads(),
        ..Facts::default()
    };
    assert_eq!(going(in_workspace), "laptop");
}

#[test]
fn facts_that_agree_fix_their_machine() {
    let facts = Facts {
        named: Some(desk()),
        reopened: Some(on("4", desk())),
        reads: vec![on("5", desk())],
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
}

#[test]
fn a_copy_on_one_machine_and_a_reopen_on_another_refuse_the_start() {
    let refused = refused(Facts {
        reopened: Some(on("4", Machine::Here)),
        copied: Some(on("5", desk())),
        ..Facts::default()
    });
    assert!(
        refused.contains("workspace 4 it reopens runs on this machine")
            && refused.contains("workspace 5 it copies runs on machine desk")
            && refused.contains("shoal move <space> --machine <name>"),
        "{refused}"
    );
}

#[test]
fn a_start_that_needs_this_machine_refuses_a_workspace_elsewhere() {
    let refused = refused(Facts {
        needs_here: Some("--here"),
        in_workspace: Some(on("3", desk())),
        ..Facts::default()
    });
    assert!(
        refused.contains("--here needs this machine")
            && refused.contains("workspace 3 that --in names runs on machine desk"),
        "{refused}"
    );
}

#[test]
fn a_start_fixed_on_a_machine_that_is_not_connected_is_refused() {
    let refused = refused(Facts {
        copied: Some(on("5", machine("desk", false))),
        ..Facts::default()
    });
    assert!(
        refused.contains("workspace 5 it copies runs on machine desk, which is not connected"),
        "{refused}"
    );
}

#[test]
fn spaces_outside_the_caller_s_scope_count_for_nothing() {
    let facts = Facts {
        reopened: Some(unreached("4", desk())),
        copied: Some(unreached("5", machine("laptop", true))),
        ..Facts::default()
    };
    assert_eq!(going(facts), "placed");
}

#[test]
fn a_refusal_never_names_the_machine_of_a_space_outside_the_caller_s_scope() {
    let refused = refused(Facts {
        named: Some(Machine::Here),
        in_workspace: Some(on("5", desk())),
        reopened: Some(unreached("6", machine("laptop", true))),
        ..Facts::default()
    });
    assert!(
        refused.contains("workspace 5 that --in names runs on machine desk")
            && !refused.contains("laptop")
            && !refused.contains("workspace 6"),
        "{refused}"
    );
}

mod properties;

fn worktree(number: &str, machine: Machine) -> LocatedWorktree {
    LocatedWorktree {
        worktree: number.to_owned(),
        machine,
    }
}

#[test]
fn a_start_goes_where_the_worktree_it_writes_is_whatever_it_reads() {
    let facts = Facts {
        written: Some(worktree("w12", desk())),
        reads: vec![on("7", Machine::Here)],
        read_worktrees: vec![worktree("w3", Machine::Here)],
        ..Facts::default()
    };
    assert_eq!(going(facts), "desk");
    let named = Facts {
        named: Some(machine("laptop", true)),
        written: Some(worktree("w12", desk())),
        ..Facts::default()
    };
    assert_eq!(going(named), "laptop");
}

#[test]
fn a_start_that_reads_worktrees_of_two_machines_names_both() {
    let refused = refused(Facts {
        read_worktrees: vec![worktree("w12", desk()), worktree("w3", Machine::Here)],
        ..Facts::default()
    });
    assert!(
        refused.contains("worktree w12 that --read names is on machine desk")
            && refused.contains("worktree w3 that --read names is on this machine"),
        "{refused}"
    );
}
