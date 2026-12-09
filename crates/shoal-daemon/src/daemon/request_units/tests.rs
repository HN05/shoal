use std::{sync::Arc, time::Duration};

use shoal_daemon_base::slow_record::Counted;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::permissions::{Permissions, PermissionsConfig};
use shoal_protocol::hub::routing::{Vouched, VouchedSpace};
use shoal_protocol::priority::Priority;
use shoal_protocol::profile::{self, Kind, Source};
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::daemon::test_daemon::TestDaemon;
use crate::protocol::{AgentMethod, DaemonMethod, Exit, ExitRequest, ExitWhen};

fn progress_of(space: SpaceSelector) -> Operation {
    Operation::Agent(AgentMethod::Progress { space })
}

#[test]
fn a_request_acts_for_the_space_it_names_by_id() {
    let named = SpaceId::from("named");
    let caller = Caller::of_space(SpaceId::from("caller"));

    let space = acted_for(&progress_of(SpaceSelector::id(&named)), &caller);

    assert_eq!(space, Some(named));
}

#[test]
fn a_request_that_names_no_space_by_id_acts_for_its_caller() {
    let caller = Caller::of_space(SpaceId::from("caller"));
    let operation = Operation::Daemon(DaemonMethod::Status);

    assert_eq!(
        acted_for(&operation, &caller),
        Some(caller.space_id.clone())
    );
    assert_eq!(acted_for(&operation, Caller::root()), None);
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

/// The space the slow request `method` from `token`, kept as `subject`,
/// acts for when its handler attributes it to nothing, as a refusal before
/// its caller is known does.
async fn kept_from(
    manager: &Arc<Manager>,
    method: impl Into<Method>,
    token: &ScopeToken,
    subject: &str,
) -> Option<SpaceId> {
    let request = Request::new(method);
    let unit = of(&request, subject).expect("a request is a unit");
    // Counted by its steps, which take it past the threshold without a clock.
    let unit = owned(unit.counting(Counted::OwnSteps), Some(token), manager);
    let slow = async {
        profile::step(Kind::StoreRun, Duration::from_secs(1), || {
            Source::Named("read")
        });
    };
    manager.slow_record.timed(unit, &None, slow).await;
    let kept = (manager.slow_record.newest_first().into_iter())
        .find(|unit| unit.subject == subject)
        .expect("the request is kept");
    kept.space
}

#[tokio::test]
async fn a_refused_scoped_request_acts_for_its_callers_space() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("refused").await;
    let selector = SpaceSelector::id(&workspace.id);
    let token = daemon.manager.spaces.issue_scope(&selector).await.unwrap();

    let status = Operation::Daemon(DaemonMethod::Status);
    let space = kept_from(&daemon.manager, status, &token, "refused here").await;

    assert_eq!(space, Some(workspace.id.clone()));
}

#[tokio::test]
async fn a_refused_forwarded_request_acts_for_its_vouched_callers_space() {
    let daemon = TestDaemon::start().await;
    let space = SpaceId::generate();
    let vouched = Vouched::Space(VouchedSpace {
        space: space.clone(),
        reads_every_space: false,
        controls_every_space: false,
        permissions: Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS),
        granted: None,
        read_only: false,
        priority: Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    });
    let held = daemon.manager.hub.hold_vouch(vouched);

    let status = Operation::Daemon(DaemonMethod::Status);
    let refused = kept_from(&daemon.manager, status, &held.token, "refused forwarded").await;

    assert_eq!(refused, Some(space));
}

#[tokio::test]
async fn a_daemon_exit_acts_for_its_scoped_callers_space() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("exiting").await;
    let selector = SpaceSelector::id(&workspace.id);
    let token = daemon.manager.spaces.issue_scope(&selector).await.unwrap();
    let exit = ExitRequest {
        exit: Exit::Restart,
        when: ExitWhen::Idle,
    };

    let space = kept_from(&daemon.manager, Method::Exit(exit), &token, "exit").await;

    assert_eq!(space, Some(workspace.id.clone()));
}
