use crate::executions::ExecutionKind;
use crate::model::AgentSession;
use crate::model::Workspace;
use crate::refusal::Reason;
use crate::stand_in::Fixture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;
use std::time::Duration;

/// A tracked agent `name` in `workspace`, reporting `session` when given.
async fn agent(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    name: &str,
    session: Option<&str>,
) -> ExecutionId {
    let id = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap()
        .plan
        .id;
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            &id,
            &shoal_protocol::executions::TrackedAgent::named(name),
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    if let Some(session) = session {
        (fixture
            .agents
            .seed_reported_session(&*fixture.daemon, &workspace.id, &id, session))
        .await
        .unwrap();
    }
    id
}

/// Why a fork from `workspace` is refused, when the refusal gives a reason.
async fn refused(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    caller: Option<&ExecutionId>,
) -> Option<Option<Reason>> {
    let session = fixture
        .agents
        .agent_session(&*fixture.daemon, &SpaceSelector::id(&workspace.id), caller)
        .await;
    session.err().map(|error| Reason::of(&error))
}

#[tokio::test]
async fn a_fork_starts_from_the_callers_agent_or_the_only_one() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("parent").await;
    let none = Some(Some(Reason::NotFound));
    assert_eq!(refused(&fixture, &workspace, None).await, none);

    let quiet = agent(&fixture, &workspace, "claude", None).await;
    let unreported = Some(Some(Reason::NotReady));
    assert_eq!(refused(&fixture, &workspace, None).await, unreported);

    (fixture
        .agents
        .seed_reported_session(&*fixture.daemon, &workspace.id, &quiet, "s1"))
    .await
    .unwrap();
    let only = AgentSession {
        agent: "claude".into(),
        session: "s1".into(),
    };
    assert_eq!(
        fixture
            .agents
            .agent_session(&*fixture.daemon, &SpaceSelector::id(&workspace.id), None)
            .await
            .unwrap(),
        only
    );

    let own = agent(&fixture, &workspace, "happy claude", Some("s2")).await;
    assert_eq!(refused(&fixture, &workspace, None).await, Some(None));
    // A caller outside the workspace's agents chooses none of them.
    let elsewhere = ExecutionId::from("elsewhere");
    assert_eq!(
        refused(&fixture, &workspace, Some(&elsewhere)).await,
        Some(None)
    );
    assert_eq!(
        fixture
            .agents
            .agent_session(
                &*fixture.daemon,
                &SpaceSelector::id(&workspace.id),
                Some(&own)
            )
            .await
            .unwrap(),
        AgentSession {
            agent: "happy-claude".into(),
            session: "s2".into(),
        }
    );
}
