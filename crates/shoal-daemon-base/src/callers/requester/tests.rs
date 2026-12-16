use super::*;

fn root() -> &'static Caller {
    Caller::root()
}

fn agent() -> Caller {
    Caller::of_space("space".into())
}

#[test]
fn only_a_scoped_caller_waits_for_a_lease_that_requires_approval() {
    let agent = agent();
    assert!(agent.needs_approval(true));
    assert!(!agent.needs_approval(false));
    assert!(!root().needs_approval(true));
    assert!(!root().needs_approval(false));
}

#[test]
fn a_scoped_caller_acts_as_an_agent_and_the_root_as_the_user() {
    assert_eq!(agent().actor(), Actor::Agent);
    assert_eq!(root().actor(), Actor::User);
}

#[test]
fn a_read_only_caller_changes_nothing() {
    let reader = Caller {
        access: super::super::Access::ReadOnly,
        ..agent()
    };
    assert!(!reader.changes_anything());
    assert!(agent().changes_anything());
}

#[test]
fn only_the_root_reads_and_controls_every_space_unasked() {
    assert!(!agent().reads_every_space());
    assert!(!agent().controls_every_space());
    assert!(root().reads_every_space());
    assert!(root().controls_every_space());
}

/// Each question the root's own act answers otherwise than a scoped
/// caller's, by name.
fn roots_own_acts(requester: &Caller) -> Vec<(&'static str, bool)> {
    vec![
        ("confirms_on_terminal", requester.confirms_on_terminal()),
        ("registers_repositories", requester.registers_repositories()),
        ("starts_in_its_terminal", requester.starts_in_its_terminal()),
        ("removes_over_holds", requester.removes_over_holds()),
        ("restores_at_top_level", requester.restores_at_top_level()),
        ("interacts_as_user", requester.interacts_as_user()),
        ("attaches_elsewhere", requester.attaches_elsewhere()),
        (
            "changes_other_repositories",
            requester.changes_other_repositories(),
        ),
        ("acts_on_any_run", requester.acts_on_any_run()),
        ("clones_repositories", requester.clones_repositories()),
        ("manages_hub", requester.manages_hub()),
        ("reads_change_log", requester.reads_change_log()),
        ("hands_on_retired_work", requester.hands_on_retired_work()),
        ("gates_merge_at_request", requester.gates_merge_at_request()),
        ("decisions reach the agent", !requester.decides_as_agent()),
        ("resolves_any_thread", requester.resolves_any_thread()),
        ("outranks_asleep_agents", requester.outranks_asleep_agents()),
        ("decides_every_request", requester.decides_every_request()),
        ("no space above", !requester.has_space_above()),
        ("sends no token", !requester.carries_token()),
    ]
}

#[test]
fn the_roots_own_acts_hold_for_the_root_alone() {
    for (question, answer) in roots_own_acts(root()) {
        assert!(answer, "the root's request: {question}");
    }
    for (question, answer) in roots_own_acts(&agent()) {
        assert!(!answer, "a scoped caller's request: {question}");
    }
}

#[test]
fn a_device_acts_as_the_user() {
    let device = Caller::device(shoal_protocol::devices::VouchedDevice {
        id: "phone".to_owned().into(),
        grant: shoal_protocol::devices::DeviceGrant::User,
    });
    assert_eq!(device.actor(), Actor::User);
    assert!(device.manages_hub());
    assert!(device.controls_every_space());
    assert!(!device.takes_approvals());
}
