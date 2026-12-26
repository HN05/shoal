use super::*;
use crate::execution_connection::tests::context;
use crate::stand_in::Fixture;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::{self, Refusal};

/// The error a refused registration answers with.
fn refusal(registered: Result<Registered, Box<Body>>) -> String {
    match registered.map(drop).unwrap_err().as_ref() {
        Body::Error { message, .. } => message.clone(),
        body => panic!("{body:?}"),
    }
}

#[tokio::test]
async fn a_chat_runs_its_one_agent_and_no_commands() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let chat = fixture.chat_in("talk", "chat", Some(&repo)).await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    // Stopped, so the wrapper below registers its agent.
    agents.end_executions(daemon, &chat).await;

    let command = refusal(register(agents, daemon, context(&chat, None)).await);
    assert!(command.contains("runs only its agent"), "{command}");
    let _agent = register(agents, daemon, context(&chat, Some("claude")))
        .await
        .map_err(|refusal| format!("{refusal:?}"))
        .unwrap();
    let second = refusal(register(agents, daemon, context(&chat, Some("codex"))).await);
    assert!(second.contains("already runs its agent"), "{second}");
}

/// A workspace that runs no agent, whose queued launch of claude starts
/// when `queued`, with the launch's entry.
async fn awaiting_agent(fixture: &Fixture, queued: bool) -> (SpaceId, Option<QueueEntryId>) {
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let workspace = fixture.workspace("queued").await;
    agents.end_executions(daemon, &workspace.id).await;
    if !queued {
        return (workspace.id, None);
    }
    let request = crate::queue::tests::queued_in(&workspace, crate::queue::tests::claude());
    let entry = agents.queue_add(daemon, request).await.unwrap();
    let entry = entry.entry.unwrap().id;
    let space = SpaceSelector::id(&workspace.id);
    agents.queue_attach(daemon, &entry, &space).await.unwrap();
    (workspace.id, Some(entry))
}

/// The registration of claude in `space`, which the starting `entry`
/// launches, if any.
fn agent_context(space: &SpaceId, entry: Option<&QueueEntryId>) -> ExecutionContext {
    ExecutionContext {
        queue_entry: entry.cloned(),
        ..context(space, Some("claude"))
    }
}

/// The kinds of the state records that the registration of an agent
/// writes, queued when `queued`.
async fn kinds_an_agent_registration_writes(queued: bool) -> &'static [&'static str] {
    let fixture = Fixture::new().await;
    let (space, entry) = awaiting_agent(&fixture, queued).await;
    let (store, daemon) = (&fixture.agents.store, &*fixture.daemon);
    let before = store.read(|db| shoal_store::log::last_sequence(db)).await;
    let before = before.unwrap();
    let context = agent_context(&space, entry.as_ref());
    let registered = register(&fixture.agents, daemon, context).await;
    let _registered = registered
        .map_err(|refusal| format!("{refusal:?}"))
        .unwrap();
    let kinds = store.read(move |db| refusals::kinds_changed_after(db, before));
    let kinds = kinds.await.unwrap().into_iter();
    kinds.map(|kind| &*kind.leak()).collect::<Vec<_>>().leak()
}

/// Register an agent, queued when `queued`, while the store refuses each
/// kind it writes in turn: the agent runs, without its entry, or neither
/// its execution is recorded nor its entry gone.
async fn refuse_each_write_of_an_agent_registration(queued: bool) {
    let kinds = kinds_an_agent_registration_writes(queued).await;
    assert!(kinds.contains(&"executions"), "{kinds:?}");
    assert_eq!(kinds.contains(&"agent_queue"), queued, "{kinds:?}");
    for kind in kinds {
        let fixture = Fixture::new().await;
        let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
        let (space, entry) = awaiting_agent(&fixture, queued).await;
        let refusal = Refusal::of(std::slice::from_ref(kind), "disk full");
        refusal.impose_in(&agents.store).await.unwrap();
        let context = agent_context(&space, entry.as_ref());
        let registered = register(agents, daemon, context).await;
        refusals::lift_in(&agents.store).await.unwrap();

        let state = agents.store.state();
        let executions = shoal_store::executions::of_space(&state, &space).len();
        let running = agents.running_agents().await.unwrap();
        let starting = match &entry {
            Some(entry) => Some(agents.queue_entry_starting(entry).await.unwrap()),
            None => None,
        };
        match registered {
            Ok(registered) => {
                let id = &registered.execution.id;
                let tracked = agents.executions.with_agent(id, |_| ()).await;
                assert!(tracked.is_some(), "{kind}");
                assert_eq!(executions, 1, "{kind}");
                assert_ne!(starting, Some(true), "{kind}: the agent's entry stays");
            }
            Err(refusal) => {
                let refusal = format!("{refusal:?}");
                assert!(refusal.contains("disk full"), "{kind}: {refusal}");
                assert_eq!(executions, 0, "{kind}: the refused execution stays");
                assert!(running.is_empty(), "{kind}");
                assert_ne!(
                    starting,
                    Some(false),
                    "{kind}: the refused agent's entry went"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_refused_write_never_runs_a_queued_agent_beside_its_entry() {
    refuse_each_write_of_an_agent_registration(true).await;
}

#[tokio::test]
async fn a_refused_write_never_runs_an_unqueued_agent_unrecorded() {
    refuse_each_write_of_an_agent_registration(false).await;
}

#[tokio::test]
async fn a_lasting_refusal_leaves_the_untracked_execution_unconnected() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let (space, entry) = awaiting_agent(&fixture, true).await;
    let entry = entry.unwrap();
    // The agent's entry goes, and so would its untracked execution.
    let full = Refusal::of(&["agent_queue", "executions"], "disk full");
    let full = full.only(refusals::Changes::Removals);
    full.impose_in(&agents.store).await.unwrap();
    let registered = register(agents, daemon, agent_context(&space, Some(&entry))).await;
    let refused = refusal(registered);
    assert!(refused.contains("disk full"), "{refused}");

    let state = agents.store.state();
    let executions = shoal_store::executions::of_space(&state, &space);
    let [kept] = executions.as_slice() else {
        panic!("the store forgot the execution it refuses to forget");
    };
    let connections = agents.executions.connections().await;
    assert!(connections.stop_channel(&kept.id).is_none());
    drop(connections);
    let tracked = agents.executions.with_agent(&kept.id, |_| ()).await;
    assert!(tracked.is_none());
    assert!(agents.queue_entry_starting(&entry).await.unwrap());
}
