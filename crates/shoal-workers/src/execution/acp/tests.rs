use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};

use super::*;

/// The agent's side of a client's pipes, which the test scripts.
struct FakeAgent {
    reader: BufReader<DuplexStream>,
    writer: DuplexStream,
}

impl FakeAgent {
    /// The next message the client sent, or `None` once it closed the
    /// agent's input.
    async fn read(&mut self) -> Option<Value> {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).await;
        assert!(read.is_ok(), "{read:?}");
        (!line.is_empty()).then(|| serde_json::from_str(&line).unwrap_or(Value::Null))
    }

    async fn write(&mut self, message: Value) {
        let written = self
            .writer
            .write_all(format!("{message}\n").as_bytes())
            .await;
        assert!(written.is_ok(), "the client closed the agent's output");
    }

    /// Read a request of `method`, answer it with `result` and return it.
    async fn answer(&mut self, method: &str, result: Value) -> Value {
        let request = self.read().await.expect("the client sent no request");
        assert_eq!(request["method"], method, "{request}");
        let id = request["id"].clone();
        self.write(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await;
        request
    }

    /// Start the session and take its first prompt, which runs until the
    /// test answers it.
    async fn take_first_prompt(&mut self) -> Value {
        let capabilities = json!({"protocolVersion": 1, "agentCapabilities": {}});
        self.answer("initialize", capabilities).await;
        self.answer("session/new", json!({"sessionId": "s1"})).await;
        let prompt = self.read().await.expect("the client sent no prompt");
        assert_eq!(prompt["method"], "session/prompt", "{prompt}");
        prompt
    }
}

/// A client serving a scripted agent, which prompts it with `Go`, and the
/// reports it makes.
fn client(
    directory: &tempfile::TempDir,
) -> (
    Client,
    FakeAgent,
    tokio::sync::mpsc::UnboundedReceiver<(Report, std::time::SystemTime)>,
) {
    let (to_agent, agent_reads) = tokio::io::duplex(1 << 16);
    let (agent_writes, from_agent) = tokio::io::duplex(1 << 16);
    let opening = Opening {
        session_file: directory.path().join("session.jsonl"),
        directories: Vec::new(),
        mcp_servers: Vec::new(),
        instructions: String::new(),
        prompt: Some("Go".into()),
    };
    let (reports, received) = Reports::to_test();
    let serving = Serving::new(&opening, directory.path(), reports);
    let io = (to_agent.compat_write(), from_agent.compat());
    let agent = FakeAgent {
        reader: BufReader::new(agent_reads),
        writer: agent_writes,
    };
    (Client::serve(serving, io), agent, received)
}

/// Wait until the client's turn is `running`.
async fn turn_is(client: &Client, running: bool) {
    let mut turn = client.turn.clone();
    let waited = turn.wait_for(|turn| *turn == running).await;
    assert!(waited.is_ok(), "the client stopped serving");
}

#[tokio::test]
async fn a_cancel_during_a_turn_sends_session_cancel_and_reports_no_end() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, mut reports) = client(&directory);
    let prompt = agent.take_first_prompt().await;
    turn_is(&client, true).await;

    client.cancel_turn();
    let cancel = agent.read().await.expect("the client sent no cancel");
    assert_eq!(cancel["method"], "session/cancel", "{cancel}");
    assert_eq!(cancel["params"]["sessionId"], "s1", "{cancel}");
    agent
        .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
            "result": {"stopReason": "cancelled"}}))
        .await;
    turn_is(&client, false).await;

    client.end().await;
    let mut states = Vec::new();
    while let Ok((report, _)) = reports.try_recv() {
        if !matches!(report, Report::Session(_)) {
            states.push(report);
        }
    }
    assert_eq!(states, [Report::State(AgentState::Working)]);
}

#[tokio::test]
async fn a_stop_between_turns_sends_no_cancel_and_closes_the_agents_input() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, _reports) = client(&directory);
    let prompt = agent.take_first_prompt().await;
    agent
        .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
            "result": {"stopReason": "end_turn"}}))
        .await;
    turn_is(&client, false).await;

    client.end().await;
    let after = agent.read().await;
    assert_eq!(after, None, "the client wrote after its stop");
}
