//! A daemon restart in the middle of an agent's restart, which the next
//! daemon carries out from the restart's record.
use super::*;
use crate::config::permissions::PermissionChange;
use crate::daemon::claims::ClaimKind;
use crate::daemon::test_support::overload::restart;
use crate::model::{AgentRestart, ExecutionPlan, Workspace};
use shoal_agents::control::ProtectionExt as _;
use shoal_agents::restarts::steps::RestartState;
use shoal_core::test_support::stalls::guard;
use shoal_ids::execution_ids::ExecutionId;

/// The change the restart makes to the agent's permissions.
fn change() -> PermissionChange {
    PermissionChange::assigned("push=direct").unwrap()
}

/// An agent that runs in a new workspace, with this test's process as its
/// wrapper and child when it `reattaches`, whose restart `in_place` the
/// daemon began: it asked the wrapper to stop the agent. Returns the
/// request, which waits for the agent to run again.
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
            // The request ends with the daemon that took it.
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

/// Reattach this test's process to `manager` as the wrapper of `plan`,
/// which waits to restore the agent its restart stopped, returning what
/// the wrapper's connection receives its stop and resume on.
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

/// Where the restart of the agent that runs as `id` stands.
async fn standing(manager: &Manager, id: &ExecutionId) -> Option<RestartState> {
    let under_way = manager.agents.restart_under_way(id).await;
    under_way.map(|under_way| under_way.state)
}

/// Resume the agent of `id` in its wrapper, as the wrapper's connection
/// does for its restart, and start it, which ends the restart.
async fn resume_in_place(manager: &Arc<Manager>, id: &ExecutionId) {
    let (in_place, change) = manager.agents.settle_restart(&**manager, id).await.unwrap();
    assert!(in_place);
    // The new daemon starts the agent with the change the request asked for.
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
    // A newer request waits for the agent the settled restart starts.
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
    // The wrapper finished; the daemon exits before it starts the new one.
    let finished = (manager.agents).finish_execution(
        &*manager,
        plan.id.clone(),
        ExecutionKind::Command,
        Some(0),
    );
    assert!(finished.await.unwrap());

    let reopened = restart(&manager).await;
    requested.abort();
    // As the daemon that starts does.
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

    // The new wrapper registers the agent from the entry that started it.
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
    (reopened.agents)
        .track_agent(
            &*reopened,
            &id,
            &TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            true,
            std::time::Duration::ZERO,
        )
        .await;
    reopened
        .agents
        .continue_restart(&*reopened, &entry, &id)
        .await;
    assert_eq!(standing(&reopened, &id).await, Some(RestartState::Resumed));
    let agents = reopened.agents.running_agents().await.unwrap();
    let agent = agents.iter().find(|agent| agent.execution == id).unwrap();
    assert_eq!(agent.restarted_from, std::slice::from_ref(&plan.id));
    reopened.agents.agent_started(&*reopened, &id).await;
    assert_eq!(standing(&reopened, &id).await, None);
}
