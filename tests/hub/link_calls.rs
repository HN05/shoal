//! The hub link calls a request for another joined machine's space makes,
//! as each daemon's `SHOAL_PROFILE` lines name them.
use super::{
    directory::{join, listed, machine, workspace},
    support::{
        fixture::{Base, home},
        wait::wait_for,
    },
};

/// A machine that joins the hub, whose daemon prints timing lines.
fn profiled() -> Base {
    Base::start_with_env(home(), ("", &[("SHOAL_PROFILE", "1")]), "app", &[])
}

/// The subjects of the `kind` timing lines `machine`'s daemon printed after
/// the first `from` bytes of its stderr.
fn timed(machine: &Base, from: usize, kind: &str) -> Vec<String> {
    let output = machine.daemon.output();
    let prefix = format!("profile {kind} ");
    (output[from..].lines())
        .filter_map(|line| line.strip_prefix(&prefix))
        .filter_map(|line| {
            line.split_once("ms ")
                .map(|(_, subject)| subject.to_owned())
        })
        .collect()
}

/// The link calls `machine`'s daemon made after the first `from` bytes of
/// its stderr as the work of one of the spans `of`, such as
/// `request space_log`, and not of its own.
fn calls_within(machine: &Base, from: usize, of: &[&str]) -> Vec<String> {
    let calls = timed(machine, from, "link").into_iter();
    calls
        .filter_map(|call| {
            let (call, outer) = call.split_once(" within ")?;
            of.contains(&outer).then(|| call.to_owned())
        })
        .collect()
}

#[test]
fn a_request_for_another_machine_s_space_makes_one_link_call_and_none_there() {
    let hub = machine(true, "app");
    let (laptop, desk) = (profiled(), profiled());
    let laptop_id = join(&laptop, &hub, "laptop");
    join(&desk, &hub, "desk");
    let there = workspace(&laptop, "on-laptop");
    let number = listed(&desk, &there, &laptop_id)["number"].to_string();
    let (desk_from, laptop_from) = (desk.daemon.output().len(), laptop.daemon.output().len());
    desk.ok(&["log", &number]);
    wait_for("the laptop's answer", || {
        let answers = timed(&laptop, laptop_from, "answer");
        answers
            .contains(&"serve space_log".to_owned())
            .then_some(())
    });
    let asked = calls_within(&desk, desk_from, &["request space_log"]);
    assert_eq!(asked, ["route space_log"]);
    let answering = ["request space_log", "answer serve space_log"];
    let answered = calls_within(&laptop, laptop_from, &answering);
    assert_eq!(answered, Vec::<String>::new());
}
