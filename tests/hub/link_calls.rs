//! The hub link calls a request for another joined machine's space makes,
//! as each daemon's `SHOAL_PROFILE` lines name them.
use super::{
    directory::{join, listed, machine, workspace},
    support::{
        fixture::{Base, home},
        wait::wait_for,
    },
};

/// The calls a daemon makes on its link while it handles a request, as
/// opposed to those it keeps making on its own, such as its reports.
const REQUEST_CALLS: &[&str] = &[
    "directory",
    "repositories",
    "owner",
    "members",
    "kept",
    "forward",
    "stream",
    "route",
    "route_stream",
];

/// A machine that joins the hub, whose daemon prints timing lines.
fn profiled() -> Base {
    Base::start_with_env(home(), ("", &[("SHOAL_PROFILE", "1")]), "app", &[])
}

/// The subjects of the `kind` timing lines `machine`'s daemon printed after
/// the first `from` bytes of its stderr.
fn timed(machine: &mut Base, from: usize, kind: &str) -> Vec<String> {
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

/// The link calls of [`REQUEST_CALLS`] `machine`'s daemon made after the
/// first `from` bytes of its stderr.
fn request_calls(machine: &mut Base, from: usize) -> Vec<String> {
    let calls = timed(machine, from, "link");
    let named = |call: &String| {
        let name = call.split(' ').next().unwrap_or_default();
        REQUEST_CALLS.contains(&name)
    };
    calls.into_iter().filter(named).collect()
}

#[test]
fn a_request_for_another_machine_s_space_makes_one_link_call_and_none_there() {
    let hub = machine(true, "app");
    let (mut laptop, mut desk) = (profiled(), profiled());
    let laptop_id = join(&laptop, &hub, "laptop");
    join(&desk, &hub, "desk");
    let there = workspace(&laptop, "on-laptop");
    let number = listed(&desk, &there, &laptop_id)["number"].to_string();
    let (desk_from, laptop_from) = (desk.daemon.output().len(), laptop.daemon.output().len());
    desk.ok(&["log", &number]);
    wait_for("the laptop's answer", || {
        let answers = timed(&mut laptop, laptop_from, "answer");
        answers
            .contains(&"serve space_log".to_owned())
            .then_some(())
    });
    assert_eq!(request_calls(&mut desk, desk_from), ["route space_log"]);
    assert_eq!(
        request_calls(&mut laptop, laptop_from),
        Vec::<String>::new()
    );
}
