use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use super::*;

/// What the client handed the test's handler.
#[derive(Default)]
struct Handed {
    records: Mutex<Vec<(String, Message)>>,
    updates: Mutex<Vec<Update>>,
    permissions: Mutex<Vec<Permission>>,
}

impl Handler for Handed {
    fn record(&self, method: &str, message: Message) {
        let mut records = self
            .records
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        records.push((method.to_owned(), message));
    }

    fn update(&self, update: Update) {
        let mut updates = self
            .updates
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        updates.push(update);
    }

    fn permission(&self, request: Permission) -> BoxFuture<'static, PermissionAnswer> {
        let answer = match request.option(PermissionKind::AllowOnce) {
            Some(id) => PermissionAnswer::Selected(id.to_owned()),
            None => PermissionAnswer::Cancelled,
        };
        let mut permissions = self
            .permissions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        permissions.push(request);
        Box::pin(async move { answer })
    }

    fn elicitation(&self, _request: Elicitation) -> BoxFuture<'static, ElicitationAnswer> {
        Box::pin(async { ElicitationAnswer::Decline })
    }
}

/// The agent's side of the connection, which the test scripts.
struct FakeAgent {
    reader: BufReader<DuplexStream>,
    writer: DuplexStream,
}

impl FakeAgent {
    async fn read(&mut self) -> Value {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).await;
        assert!(
            read.is_ok_and(|read| read > 0),
            "the client sent no message"
        );
        serde_json::from_str(&line).unwrap_or(Value::Null)
    }

    async fn write(&mut self, message: Value) {
        let line = format!("{message}\n");
        let written = self.writer.write_all(line.as_bytes()).await;
        assert!(written.is_ok(), "the client closed its input");
    }

    /// Read a request of `method` and answer it with `result`; the request's
    /// parameters.
    async fn answer(&mut self, method: &str, result: Value) -> Value {
        let request = self.read().await;
        assert_eq!(request["method"], method, "{request}");
        let id = request["id"].clone();
        self.write(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await;
        request["params"].clone()
    }

    async fn initialize(&mut self, session_capabilities: Value) -> Value {
        let capabilities = json!({"sessionCapabilities": session_capabilities});
        self.answer(
            "initialize",
            json!({"protocolVersion": 1, "agentCapabilities": capabilities}),
        )
        .await;
        self.answer("session/new", json!({"sessionId": "s1"})).await
    }
}

/// A client served with `handler`, and the agent at the other end.
fn pipes() -> ((DuplexStream, DuplexStream), FakeAgent) {
    let (to_agent, agent_reads) = tokio::io::duplex(1 << 16);
    let (agent_writes, from_agent) = tokio::io::duplex(1 << 16);
    let agent = FakeAgent {
        reader: BufReader::new(agent_reads),
        writer: agent_writes,
    };
    ((to_agent, from_agent), agent)
}

fn setup() -> Setup {
    Setup {
        cwd: "/work".into(),
        additional_directories: vec!["/extra".into()],
        mcp_servers: vec![McpServer {
            name: "docs".into(),
            command: "/bin/docs".into(),
            args: vec!["--serve".into()],
            env: vec![("TOKEN".into(), "1".into())],
        }],
        instructions: "Follow the rules.".into(),
    }
}

/// Run `client` against an agent that `agent` scripts.
async fn run<T>(
    handler: Arc<Handed>,
    client: impl AsyncFnOnce(Agent) -> T,
    agent: impl AsyncFnOnce(FakeAgent),
) -> T {
    let ((to_agent, from_agent), fake) = pipes();
    let io = (to_agent.compat_write(), from_agent.compat());
    let (connected, ()) = tokio::join!(connect(io, handler, client), agent(fake));
    connected.unwrap_or_else(|error| panic!("{error:#}"))
}

#[tokio::test]
async fn session_takes_what_the_agent_advertises() {
    let handler = Arc::new(Handed::default());
    let new_session = Arc::new(Mutex::new(Value::Null));
    let seen = new_session.clone();
    let took = run(
        handler,
        async |agent| {
            agent
                .start(setup())
                .await
                .map(|started| started.took_instructions)
        },
        async move |mut agent| {
            let capabilities = json!({"systemPrompt": {}, "additionalDirectories": {}});
            *seen.lock().unwrap_or_else(|error| error.into_inner()) =
                agent.initialize(capabilities).await;
        },
    )
    .await;
    assert!(matches!(took, Ok(true)), "{took:?}");
    let new_session = new_session
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert_eq!(new_session["cwd"], "/work");
    assert_eq!(new_session["additionalDirectories"], json!(["/extra"]));
    assert_eq!(
        new_session["systemPrompt"]["content"][0]["text"],
        "Follow the rules."
    );
    assert_eq!(
        new_session["mcpServers"],
        json!([{"name": "docs", "command": "/bin/docs", "args": ["--serve"],
                "env": [{"name": "TOKEN", "value": "1"}]}])
    );
}

#[tokio::test]
async fn session_leaves_out_what_the_agent_does_not_advertise() {
    let handler = Arc::new(Handed::default());
    let new_session = Arc::new(Mutex::new(Value::Null));
    let seen = new_session.clone();
    let took = run(
        handler,
        async |agent| {
            agent
                .start(setup())
                .await
                .map(|started| started.took_instructions)
        },
        async move |mut agent| {
            *seen.lock().unwrap_or_else(|error| error.into_inner()) =
                agent.initialize(json!({})).await;
        },
    )
    .await;
    assert!(matches!(took, Ok(false)), "{took:?}");
    let new_session = new_session
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert_eq!(new_session.get("systemPrompt"), None);
    assert_eq!(new_session.get("additionalDirectories"), None);
}

#[tokio::test]
async fn prompt_ends_with_the_agents_stop_reason_after_its_updates() {
    let handler = Arc::new(Handed::default());
    let ended = run(
        handler.clone(),
        async |agent| {
            let started = agent.start(setup()).await?;
            anyhow::Ok(started.session.prompt("Fix the bug".into()).await)
        },
        async |mut agent| {
            agent.initialize(json!({})).await;
            let prompt = agent.read().await;
            let plan = json!({"sessionUpdate": "plan", "entries": [
                {"content": "Read", "priority": "high", "status": "completed"},
                {"content": "Fix", "priority": "high", "status": "in_progress"}]});
            let message = json!({"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Cannot."}});
            for update in [plan, message] {
                agent
                    .write(json!({"jsonrpc": "2.0", "method": "session/update",
                        "params": {"sessionId": "s1", "update": update}}))
                    .await;
            }
            agent
                .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
                    "result": {"stopReason": "refusal"}}))
                .await;
        },
    )
    .await;
    assert!(matches!(ended, Ok(Ok(StopReason::Refusal))), "{ended:?}");
    let updates = handler
        .updates
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let step = |content: &str, status| PlanStep {
        content: content.into(),
        status,
    };
    assert_eq!(
        *updates,
        [
            Update::Plan(vec![
                step("Read", StepStatus::Completed),
                step("Fix", StepStatus::InProgress)
            ]),
            Update::AgentMessage("Cannot.".into())
        ]
    );
    let records = handler
        .records
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let methods: Vec<&str> = records.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "session/prompt",
            "session/update",
            "session/update",
            "session/prompt"
        ]
    );
    let Message::Params(prompt) = &records[0].1 else {
        panic!("a prompt's params: {:?}", records[0]);
    };
    assert_eq!(prompt["prompt"][0]["text"], "Fix the bug");
    let Message::Result(answer) = &records[3].1 else {
        panic!("the prompt's answer: {:?}", records[3]);
    };
    assert_eq!(answer["stopReason"], "refusal");
}

#[tokio::test]
async fn prompt_whose_agent_closes_its_output_ends_disconnected() {
    let handler = Arc::new(Handed::default());
    let ended = run(
        handler,
        async |agent| {
            let started = agent.start(setup()).await?;
            anyhow::Ok(started.session.prompt("Go".into()).await)
        },
        async |mut agent| {
            agent.initialize(json!({})).await;
            agent.read().await;
            drop(agent);
        },
    )
    .await;
    assert!(
        matches!(&ended, Ok(Err(TurnError::Disconnected(_)))),
        "{ended:?}"
    );
}

#[tokio::test]
async fn prompt_the_agent_answers_with_an_error_fails_with_it() {
    let handler = Arc::new(Handed::default());
    let ended = run(
        handler.clone(),
        async |agent| {
            let started = agent.start(setup()).await?;
            anyhow::Ok(started.session.prompt("Go".into()).await)
        },
        async |mut agent| {
            agent.initialize(json!({})).await;
            let prompt = agent.read().await;
            agent
                .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
                    "error": {"code": -32603, "message": "quota exceeded"}}))
                .await;
        },
    )
    .await;
    let expected = TurnError::Agent {
        code: -32603,
        message: "quota exceeded".into(),
        data: None,
    };
    assert!(
        matches!(&ended, Ok(Err(error)) if *error == expected),
        "{ended:?}"
    );
    let records = handler
        .records
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let answer = records.last().map(|(_, message)| message);
    let Some(Message::Error(error)) = answer else {
        panic!("the prompt's error: {records:?}");
    };
    assert_eq!(error["code"], -32603);
}

#[tokio::test]
async fn permission_request_gets_the_handlers_answer() {
    let handler = Arc::new(Handed::default());
    let answer = Arc::new(Mutex::new(Value::Null));
    let seen = answer.clone();
    let ended = run(
        handler.clone(),
        async |agent| {
            let started = agent.start(setup()).await?;
            anyhow::Ok(started.session.prompt("Go".into()).await)
        },
        async move |mut agent| {
            agent.initialize(json!({})).await;
            let prompt = agent.read().await;
            let options = json!([
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "once", "name": "Once", "kind": "allow_once"},
                {"optionId": "no", "name": "No", "kind": "reject_once"}]);
            agent
                .write(
                    json!({"jsonrpc": "2.0", "id": 90, "method": "session/request_permission",
                    "params": {"sessionId": "s1", "options": options,
                        "toolCall": {"toolCallId": "t1", "title": "Run tests"}}}),
                )
                .await;
            *seen.lock().unwrap_or_else(|error| error.into_inner()) = agent.read().await;
            agent
                .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
                    "result": {"stopReason": "end_turn"}}))
                .await;
        },
    )
    .await;
    assert!(matches!(ended, Ok(Ok(StopReason::EndTurn))), "{ended:?}");
    let answer = answer.lock().unwrap_or_else(|error| error.into_inner());
    assert_eq!(answer["id"], 90);
    assert_eq!(
        answer["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "once"})
    );
    let permissions = handler
        .permissions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert_eq!(permissions[0].title.as_deref(), Some("Run tests"));
}

#[tokio::test]
async fn cancel_sends_the_sessions_cancel_notification() {
    let handler = Arc::new(Handed::default());
    let cancelled = Arc::new(Mutex::new(Value::Null));
    let seen = cancelled.clone();
    let sent = run(
        handler,
        async |agent| {
            let started = agent.start(setup()).await?;
            started.session.cancel()
        },
        async move |mut agent| {
            agent.initialize(json!({})).await;
            *seen.lock().unwrap_or_else(|error| error.into_inner()) = agent.read().await;
        },
    )
    .await;
    assert!(sent.is_ok(), "{sent:?}");
    let cancelled = cancelled.lock().unwrap_or_else(|error| error.into_inner());
    assert_eq!(cancelled["method"], "session/cancel");
    assert_eq!(cancelled["params"]["sessionId"], "s1");
}
