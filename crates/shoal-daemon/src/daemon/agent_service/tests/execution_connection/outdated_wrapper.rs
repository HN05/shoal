//! The wake of an agent whose wrapper an upgrade left on another protocol.
use super::restarts::{reattached_speaking, running};
use super::*;
use crate::daemon::test_support::overload::restart;
use crate::state::AgentState;
use shoal_protocol::agent_ends::EndCause;
use std::time::Duration;

/// A message to the idle `agent` of a wrapper that reattached with an older
/// protocol, once the daemon stopped the wrapper for it.
struct Stopped {
    _root: tempfile::TempDir,
    upgraded: Arc<Manager>,
    workspace: crate::model::Workspace,
    execution: shoal_ids::execution_ids::ExecutionId,
    wrapper_side: BufReader<UnixStream>,
    recover: bool,
    cause: EndCause,
}

/// Its wrapper `asks` for the wake, or is stuck on an earlier one.
async fn stopped_for_a_message((agent, resumable): (&str, bool), asks: bool) -> Stopped {
    let (root, manager) = manager().await;
    let (workspace, started, child) = running(&manager, root.path()).await;
    let upgraded = restart(&manager).await;
    let (older, agent) = (crate::protocol::VERSION - 1, Some(agent));
    let (mut wrapper_side, _reattaching) =
        reattached_speaking(&upgraded, &started.plan, &child, agent, resumable, older).await;
    let space = SpaceSelector::id(&workspace.id);
    let execution = started.plan.id.clone();
    (upgraded.agents)
        .set_agent_state(
            &*upgraded,
            &space,
            AgentState::Idle,
            Some(execution.clone()),
            None,
        )
        .await
        .unwrap();
    let message = "Review the new head".into();
    (upgraded.coordination)
        .send_space_message(&*upgraded, Caller::root(), &space, message, Vec::new())
        .await
        .unwrap();

    let waiting = asks.then(|| {
        let upgraded = upgraded.clone();
        tokio::spawn(async move { upgraded.wait_agent_wake(&space, true, None).await })
    });
    let sweeping = tokio::spawn({
        let upgraded = upgraded.clone();
        async move {
            loop {
                (upgraded.agents)
                    .replace_outdated_wrappers(&*upgraded)
                    .await;
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    });
    let acting = tokio::spawn(crate::daemon::turn_ends::run(upgraded.clone()));
    let control: Control = read(&mut wrapper_side).await;
    let Control::OverloadStop {
        protection,
        recover,
    } = control
    else {
        panic!("expected a stop, got {control:?}")
    };
    if let Some(waiting) = waiting {
        assert!(
            !waiting.is_finished(),
            "the older wrapper heard of the wake"
        );
        waiting.abort();
    }
    sweeping.abort();
    acting.abort();
    Stopped {
        _root: root,
        upgraded,
        workspace,
        execution,
        wrapper_side,
        recover,
        cause: protection.cause,
    }
}

#[tokio::test]
async fn a_message_restarts_an_idle_agent_under_an_outdated_wrapper() {
    let stopped = stopped_for_a_message(("codex", true), true).await;
    assert!(stopped.recover);
    assert_eq!(stopped.cause, EndCause::Restart);
}

#[tokio::test]
async fn a_message_leaves_an_idle_acp_agent_under_an_outdated_wrapper_to_the_queue() {
    let mut stopped = stopped_for_a_message(("opencode", false), false).await;
    assert!(!stopped.recover);
    assert_eq!(stopped.cause, EndCause::IdleSleep);

    let paused = ExecutionEvent::Paused {
        memory: None,
        ended: None,
        closed: false,
        environment: Default::default(),
    };
    protocol::write(stopped.wrapper_side.get_mut(), &paused)
        .await
        .unwrap();
    let saved: Control = read(&mut stopped.wrapper_side).await;
    let queued = shoal_protocol::executions::Restorer::Queue;
    assert!(
        matches!(&saved, Control::Saved { restorer } if *restorer == queued),
        "{saved:?}"
    );
    let agents = &stopped.upgraded.agents;
    let requested = agents.restore_requests_of(&stopped.workspace.id).await;
    let requested: Vec<_> = requested.into_iter().map(|(id, _)| id).collect();
    assert_eq!(requested, [stopped.execution]);
    // Shoal undoes the stop on its own.
    let alerts = stopped.upgraded.notifications.list(false, 10).await;
    let alerts = alerts.unwrap();
    assert!(
        !(alerts.iter()).any(|alert| alert.message.contains("Stopping")),
        "{alerts:?}"
    );
}
