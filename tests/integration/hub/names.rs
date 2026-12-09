//! Renaming the hub's members, and a joined machine's copy of its name.
use serde_json::Value;

use super::{
    directory::{join, machine},
    numbers::reroute,
    support::{fixture::Base, wait::wait_for},
};

/// The name `machine` holds of itself as a member of its hub.
fn own_name(machine: &Base) -> Value {
    machine.ok(&["status"])["daemon"]["hub"]["membership"]["name"].clone()
}

/// The ID of the member the hub lists as `name`, if any.
fn listed_as(hub: &Base, name: &str) -> Option<Value> {
    let overview = hub.ok(&["network", "ls"]);
    (overview["members"].as_array().unwrap().iter())
        .find(|member| member["name"] == name)
        .map(|member| member["id"].clone())
}

/// A hub whose own machine, number 1, has a name of the test's, whatever
/// the host's.
fn hub() -> Base {
    let hub = machine(true, "app");
    hub.ok(&["network", "rename", "1", "shoal-test-hub"]);
    hub
}

#[test]
fn a_connected_machine_renamed_from_itself_or_the_hub_learns_its_name() {
    let hub = hub();
    let laptop = machine(false, "app");
    let id = join(&laptop, &hub, "laptop");

    let renamed = laptop.ok(&["network", "rename", "laptop", "desk"]);
    assert_eq!(
        (&renamed["previous"], &renamed["member"]["name"]),
        (&"laptop".into(), &"desk".into())
    );
    assert_eq!(listed_as(&hub, "desk"), Some(id.clone().into()));
    assert_eq!(own_name(&laptop), "desk");

    hub.ok(&["network", "rename", &id, "studio"]);
    assert_eq!(own_name(&laptop), "studio");
}

#[test]
fn an_offline_machine_learns_its_new_name_when_it_connects() {
    let hub = hub();
    let laptop = machine(false, "app");
    let id = join(&laptop, &hub, "laptop");
    reroute(&laptop, Some("false"));

    hub.ok(&["network", "rename", "laptop", "desk"]);
    assert_eq!(listed_as(&hub, "desk"), Some(id.into()));
    assert_eq!(own_name(&laptop), "laptop");

    reroute(&laptop, None);
    wait_for("the machine's new name", || {
        (own_name(&laptop) == "desk").then_some(())
    });
}
