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

#[test]
fn an_executions_connection_is_no_unit_of_its_own() {
    let execute = r#"{"execute":{"space":"fix","wrapper":{"pid":2,"birth":"b"},"kind":"command"}}"#;
    let execute = Request::new(serde_json::from_str::<Method>(execute).unwrap());
    let check = Request::new(Operation::Execution(ExecutionMethod::CheckMerge));

    assert!(of(&execute, "execute").is_none());
    assert!(of(&check, "check_merge").is_some());
}

#[tokio::test]
async fn a_refused_scoped_request_acts_for_its_callers_space() {
    use shoal_protocol::profile::{self, Kind, Source};
    use std::time::Duration;
    let daemon = crate::daemon::test_daemon::TestDaemon::start().await;
    let manager = &daemon.manager;
    let new = crate::daemon::workspace::NewWorkspace::default();
    let workspace = manager.spaces.create_workspace_with(
        &**manager,
        &daemon.repository.id,
        "refused".into(),
        None,
        new,
    );
    let workspace = workspace.await.unwrap();
    let token = (manager.spaces)
        .issue_scope(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let operation = Operation::Daemon(DaemonMethod::Status);
    // Its steps take it past the threshold without a clock.
    let unit = Unit::new(UnitKind::Request, "refused status").counting(Counted::OwnSteps);
    let refused = async {
        profile::step(Kind::StoreRun, Duration::from_secs(1), || {
            Source::Named("read")
        });
        attribute_refused(manager, &operation, Some(&token)).await;
    };

    slow_record::timed(unit, &None, refused).await;

    let kept: Vec<_> = (slow_record::record().newest_first().into_iter())
        .filter(|unit| unit.subject == "refused status")
        .map(|unit| unit.space)
        .collect();
    assert_eq!(kept, [Some(workspace.id.clone())]);
}
