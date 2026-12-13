use super::*;
use crate::execution_connection::tests::context;
use crate::stand_in::Fixture;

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
