use shoal_daemon_base::slow_record::Counted;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::protocol::{AgentMethod, DaemonMethod};

fn progress_of(space: SpaceSelector) -> Operation {
    Operation::Agent(AgentMethod::Progress { space })
}

#[test]
fn a_request_acts_for_the_space_it_names_by_id() {
    let named = SpaceId::from("named");
    let caller = Caller::of_space(SpaceId::from("caller"));

    let space = acted_for(&progress_of(SpaceSelector::id(&named)), Some(&caller));

    assert_eq!(space, Some(named));
}

#[test]
fn a_request_that_names_no_space_by_id_acts_for_its_caller() {
    let caller = Caller::of_space(SpaceId::from("caller"));
    let operation = Operation::Daemon(DaemonMethod::Status);

    assert_eq!(
        acted_for(&operation, Some(&caller)),
        Some(caller.space_id.clone())
    );
    assert_eq!(acted_for(&operation, None), None);
}

#[test]
fn a_request_that_keeps_its_connection_counts_only_its_steps() {
    let wait = Request::new(Operation::Agent(AgentMethod::WaitAgentUpdates {
        space: SpaceSelector::id(&SpaceId::from("space")),
    }));
    let status = Request::new(Operation::Daemon(DaemonMethod::Status));

    assert_eq!(
        of(&wait, "wait").map(|unit| unit.counted),
        Some(Counted::OwnSteps)
    );
    assert_eq!(
        of(&status, "status").map(|unit| unit.counted),
        Some(Counted::Elapsed)
    );
}
