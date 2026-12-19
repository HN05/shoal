use serde_json::Value;

use super::{
    directory::{hub_machine, listed},
    routing::{Tree, scope_of, tree_sharing_config, working},
    support::{fixture::Base, printed, wait::wait_for},
};

/// `shoal approvals` run as a process of the space `id` on `machine`.
fn as_space(machine: &Base, id: &str, args: &[&str]) -> std::process::Output {
    let mut command = machine.command();
    command.env("SHOAL_SCOPE_TOKEN", scope_of(machine, id));
    machine.output(command.args(args).arg("--json"))
}

/// The request the space `id` on `machine` makes to reserve the port `web`.
fn asks_for_port(machine: &Base, id: &str) -> Value {
    let asked = as_space(
        machine,
        id,
        &["acquire", "port", "web", "--reason", "serve preview"],
    );
    assert_eq!(asked.status.code(), Some(2), "{}", printed(&asked));
    let pending: Value = serde_json::from_slice(&asked.stdout).unwrap();
    assert_eq!(pending["code"], "approval_pending", "{pending}");
    pending["request"].clone()
}

#[test]
fn a_coordinator_approves_its_remote_child_s_request_under_its_own_grant() {
    let Tree {
        hub,
        laptop,
        coordinator,
        child,
        ..
    } = tree_sharing_config(
        "[ports.web]\nrequires_approval = true\napproval_lifetime = \"workspace\"\n",
    );
    let own = asks_for_port(&hub, &coordinator);
    hub.ok(&["approvals", "--approve", own["selector"].as_str().unwrap()]);

    wait_for("the coordinator's agent at the laptop", || {
        (listed(&laptop, &coordinator, &hub_machine(&hub))["agent"] == true).then_some(())
    });
    working(&laptop, &child);
    let asked = asks_for_port(&laptop, &child);
    let number = asked["selector"].as_str().unwrap();
    wait_for("the request routed to the coordinator", || {
        let routed = laptop.ok(&["approvals", number]);
        (routed["decider"] == coordinator.as_str()).then_some(())
    });
    let approved = as_space(&hub, &coordinator, &["approvals", "--approve", number]);
    assert!(approved.status.success(), "{}", printed(&approved));
    let decided = laptop.ok(&["approvals", number]);
    assert_eq!(decided["status"], "approved", "{decided}");
}
