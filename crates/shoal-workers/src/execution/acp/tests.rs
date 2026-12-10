use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{updates::Delivery, *};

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

/// What a client asked of its updates.
#[derive(Debug, PartialEq)]
enum Call {
    AwaitDue(bool),
    Take { during_turn: bool },
    Acknowledged(&'static str),
}

/// Updates that wait for the agent from the start: each take hands out the
/// next of `waiting`, which a wait for them finds due while one is left.
struct FakeUpdates {
    waiting: Mutex<VecDeque<Option<&'static str>>>,
    calls: tokio::sync::mpsc::UnboundedSender<Call>,
    /// Whether the client runs a turn.
    turn: Arc<OnceLock<watch::Receiver<bool>>>,
}

impl Source for FakeUpdates {
    fn await_due(&self, due: bool) -> BoxFuture<'_, ()> {
        let _ = self.calls.send(Call::AwaitDue(due));
        let left = !self.waiting.lock().unwrap().is_empty();
        Box::pin(async move {
            if due && !left {
                std::future::pending::<()>().await;
            }
        })
    }

    fn take(&self) -> BoxFuture<'_, Option<Delivery>> {
        let during_turn = self.turn.get().is_some_and(|turn| *turn.borrow());
        let _ = self.calls.send(Call::Take { during_turn });
        let next = self.waiting.lock().unwrap().pop_front().flatten();
        let calls = self.calls.clone();
        Box::pin(std::future::ready(next.map(|prompt| Delivery {
            prompt: prompt.to_owned(),
            acknowledge: Box::pin(async move {
                let _ = calls.send(Call::Acknowledged(prompt));
            }),
        })))
    }
}

/// A client serving a scripted agent, which prompts it with `Go` and then
/// with what `waiting` hands out, the reports it makes and what it asks of
/// its updates.
fn client(
    directory: &tempfile::TempDir,
    waiting: Vec<Option<&'static str>>,
) -> (
    Client,
    FakeAgent,
    UnboundedReceiver<(Report, std::time::SystemTime)>,
    UnboundedReceiver<Call>,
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
    let (calls, asked) = tokio::sync::mpsc::unbounded_channel();
    let turn = Arc::new(OnceLock::new());
    let updates = FakeUpdates {
        waiting: Mutex::new(waiting.into()),
        calls,
        turn: turn.clone(),
    };
    let serving = Serving::new(&opening, directory.path(), reports, Box::new(updates));
    let _ = turn.set(serving.turns.subscribe());
    let io = (to_agent.compat_write(), from_agent.compat());
    let agent = FakeAgent {
        reader: BufReader::new(agent_reads),
        writer: agent_writes,
    };
    (Client::serve(serving, io), agent, received, asked)
}

/// The text of `prompt`, a `session/prompt` request.
fn prompt_text(prompt: &Value) -> &str {
    assert_eq!(prompt["method"], "session/prompt", "{prompt}");
    prompt["params"]["prompt"][0]["text"].as_str().unwrap_or("")
}

/// The next `count` calls the client makes of its updates.
async fn calls(asked: &mut UnboundedReceiver<Call>, count: usize) -> Vec<Call> {
    let mut calls = Vec::new();
    while calls.len() < count {
        calls.push(asked.recv().await.expect("the client stopped serving"));
    }
    calls
}

/// The reports the client made so far, but the session's.
fn made(reports: &mut UnboundedReceiver<(Report, std::time::SystemTime)>) -> Vec<Report> {
    let mut made = Vec::new();
    while let Ok((report, _)) = reports.try_recv() {
        if !matches!(report, Report::Session(_)) {
            made.push(report);
        }
    }
    made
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
    let (client, mut agent, mut reports, _asked) = client(&directory, Vec::new());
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
    assert_eq!(made(&mut reports), [Report::State(AgentState::Working)]);
}

#[tokio::test]
async fn a_stop_between_turns_sends_no_cancel_and_closes_the_agents_input() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, _reports, _asked) = client(&directory, Vec::new());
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

/// Answer `prompt` as a turn that ended.
async fn end_turn(agent: &mut FakeAgent, prompt: &Value) {
    agent
        .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
            "result": {"stopReason": "end_turn"}}))
        .await;
}

#[tokio::test]
async fn updates_that_wait_during_a_turn_go_as_the_next_prompt_once_it_ends() {
    let directory = tempfile::tempdir().unwrap();
    let comment = "New activity on this workspace's issues and PRs: a comment";
    let (client, mut agent, mut reports, mut asked) = client(&directory, vec![Some(comment)]);
    let first = agent.take_first_prompt().await;
    end_turn(&mut agent, &first).await;

    let next = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&next), comment);
    let expected = [
        Call::AwaitDue(true),
        Call::Take { during_turn: false },
        Call::Acknowledged(comment),
    ];
    assert_eq!(calls(&mut asked, 3).await, expected);
    end_turn(&mut agent, &next).await;
    assert_eq!(calls(&mut asked, 1).await, [Call::AwaitDue(true)]);

    client.end().await;
    // The take recorded the woken turn's start, so the wrapper reports
    // only its end.
    let expected = [
        Report::State(AgentState::Working),
        Report::TurnEnded(None),
        Report::TurnEnded(None),
    ];
    assert_eq!(made(&mut reports), expected);
}

#[tokio::test]
async fn a_wake_with_nothing_to_take_waits_until_the_next_one() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, _reports, mut asked) = client(&directory, vec![None, Some("Later")]);
    let first = agent.take_first_prompt().await;
    end_turn(&mut agent, &first).await;

    let next = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&next), "Later");
    let expected = [
        Call::AwaitDue(true),
        Call::Take { during_turn: false },
        Call::AwaitDue(false),
        Call::AwaitDue(true),
        Call::Take { during_turn: false },
    ];
    assert_eq!(calls(&mut asked, 5).await, expected);
    end_turn(&mut agent, &next).await;
    turn_is(&client, false).await;
    client.end().await;
}
