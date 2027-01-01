use super::*;
use crate::config::permissions::PermissionChange;
use crate::daemon::claims::ClaimKind;
use crate::daemon::test_support::overload::restart;
use crate::model::{AgentRestart, ExecutionPlan, Space, Workspace};
use shoal_agents::control::ProtectionExt as _;
use shoal_agents::restarts::steps::RestartState;
use shoal_core::test_support::stalls::guard;
use shoal_ids::execution_ids::ExecutionId;

fn change() -> PermissionChange {
    PermissionChange::assigned("push=direct").unwrap()
}

async fn restarting(
    manager: &Arc<Manager>,
    root: &std::path::Path,
    in_place: bool,
    reattaches: bool,
) -> (Workspace, ExecutionPlan, tokio::task::JoinHandle<()>) {
    let path = repository(root, "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "restarting".into(), None, None, None)
        .await
        .unwrap();
    let wrapper = own_process();
    let started = (manager.agents)
        .begin_execution(
            &**manager,
            workspace.id.as_str(),
            reattaches.then(|| wrapper.clone()),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = started.plan.id.clone();
    if reattaches {
        (manager.agents)
            .record_execution_child(id.clone(), Some(wrapper.clone()), wrapper.pid)
            .await
            .unwrap();
    }
    (manager.agents)
        .track_agent(
            &**manager,
            &id,
            &TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            true,
            std::time::Duration::ZERO,
        )
        .await;
    let requested = tokio::spawn({
        let (manager, space) = (manager.clone(), SpaceSelector::id(&workspace.id));
        let restart = AgentRestart {
            in_place,
            change: Some(change()),
            ..Default::default()
        };
        async move {
            let _ = (manager.agents)
                .restart_space(&*manager, Caller::root(), &space, None, restart)
                .await;
        }
    });
    let mut stop = started.stop;
    guard("the stop", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    // The first daemon can still write the claim release after the wrapper gets the stop.
    let released = manager
        .claims
        .released(ClaimKind::RestartDecision, workspace.id.as_str());
    guard("the release", released).await.unwrap();
    (workspace, started.plan, requested)
}

fn own_process() -> crate::process::identity::Identity {
    crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap()
}

async fn reattach_waiting(
    manager: &Arc<Manager>,
    plan: &ExecutionPlan,
) -> tokio::sync::watch::Receiver<bool> {
    let wrapper = own_process();
    let request = Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution: plan.id.clone(),
        wrapper: wrapper.clone(),
        child: Some(wrapper.clone()),
        group_id: wrapper.pid,
        scope_token: plan.scope_token.clone(),
        agent: Some("claude".into()),
        recover: true,
        running_ms: 0,
        awaiting_restore: Some(crate::model::Protection::restart()),
        between_runs: false,
        reports_status: false,
        space_number: None,
    };
    (manager.agents.reattach_execution(&**manager, &request))
        .await
        .unwrap()
        .stop
}

async fn standing(manager: &Manager, id: &ExecutionId) -> Option<RestartState> {
    let under_way = manager.agents.restart_under_way(id).await;
    under_way.map(|under_way| under_way.state)
}

async fn resume_in_place(manager: &Arc<Manager>, id: &ExecutionId) {
    let (in_place, change) = manager.agents.settle_restart(&**manager, id).await.unwrap();
    assert!(in_place);
    assert_eq!(change, Some(self::change()));
    let resumed = manager.agents.resume_agent_execution(&**manager, id, None);
    assert!(resumed.await.unwrap());
    assert_eq!(standing(manager, id).await, Some(RestartState::Resumed));
    manager.agents.agent_started(&**manager, id).await;
    assert_eq!(standing(manager, id).await, None);
}

#[tokio::test]
async fn a_daemon_restart_before_the_wrapper_settles_a_restart_leaves_it_to_the_next() {
    let (root, manager) = manager().await;
    let (_workspace, plan, requested) = restarting(&manager, root.path(), true, true).await;
    assert_eq!(
        standing(&manager, &plan.id).await,
        Some(RestartState::Begun)
    );

    let reopened = restart(&manager).await;
    requested.abort();
    let _wrapper = reattach_waiting(&reopened, &plan).await;
    assert_eq!(
        standing(&reopened, &plan.id).await,
        Some(RestartState::Begun)
    );
    resume_in_place(&reopened, &plan.id).await;
}

#[tokio::test]
async fn a_daemon_restart_after_the_wrapper_settled_a_restart_keeps_how_it_settled() {
    let (root, manager) = manager().await;
    let (workspace, plan, requested) = restarting(&manager, root.path(), true, true).await;
    manager
        .agents
        .settle_restart(&*manager, &plan.id)
        .await
        .unwrap();

    let reopened = restart(&manager).await;
    requested.abort();
    let _wrapper = reattach_waiting(&reopened, &plan).await;
    assert_eq!(
        standing(&reopened, &plan.id).await,
        Some(RestartState::Settled)
    );
    let newer = AgentRestart {
        in_place: false,
        ..Default::default()
    };
    let newer_request = tokio::spawn({
        let (reopened, space) = (reopened.clone(), SpaceSelector::id(&workspace.id));
        let newer = newer.clone();
        async move {
            let _ = (reopened.agents)
                .restart_space(&*reopened, Caller::root(), &space, None, newer)
                .await;
        }
    });
    let kept = || {
        let id = workspace.id.clone();
        (reopened.store).read(move |db| shoal_agents::restarts::record::current(db.state(), &id))
    };
    while kept().await.unwrap().is_none() {
        tokio::task::yield_now().await;
    }
    resume_in_place(&reopened, &plan.id).await;
    newer_request.abort();
    let kept = kept().await.unwrap();
    assert_eq!(kept, Some(newer));
}

#[tokio::test]
async fn a_daemon_restart_after_the_wrapper_finished_starts_the_agent_in_a_new_one() {
    let (root, manager) = manager().await;
    let (workspace, plan, requested) = restarting(&manager, root.path(), false, false).await;
    let (in_place, change) = manager
        .agents
        .settle_restart(&*manager, &plan.id)
        .await
        .unwrap();
    assert!(!in_place);
    (manager
        .agents
        .hand_over_restart(&*manager, &plan.id, change))
    .await
    .unwrap();
    let finished = (manager.agents).finish_execution(
        &*manager,
        plan.id.clone(),
        ExecutionKind::Command,
        Some(0),
    );
    assert!(finished.await.unwrap());

    let reopened = restart(&manager).await;
    requested.abort();
    (reopened.agents)
        .continue_interrupted_renewals(&*reopened)
        .await;
    let renewals = (reopened.store)
        .read(|db| shoal_agents::restarts::record::renewals(db.state()))
        .await
        .unwrap();
    let [renewal] = renewals.as_slice() else {
        panic!("expected the restart in a new wrapper: {renewals:?}");
    };
    let entry = renewal.entry.clone().expect("the new wrapper's start");

    let new = (reopened.agents)
        .begin_execution(
            &*reopened,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = new.plan.id.clone();
    let (space, agent) = (Space::from(workspace), TrackedAgent::named("claude"));
    (reopened.agents)
        .track_registered_agent(&*reopened, &space, (&id, &agent, true), Some(&entry))
        .await
        .unwrap();
    assert_eq!(standing(&reopened, &id).await, Some(RestartState::Resumed));
    let agents = reopened.agents.running_agents().await.unwrap();
    let agent = agents.iter().find(|agent| agent.execution == id).unwrap();
    assert_eq!(agent.restarted_from, std::slice::from_ref(&plan.id));
    reopened.agents.agent_started(&*reopened, &id).await;
    assert_eq!(standing(&reopened, &id).await, None);
}
