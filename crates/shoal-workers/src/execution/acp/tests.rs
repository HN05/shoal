use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};
use tokio::sync::mpsc::UnboundedReceiver;

use shoal_protocol::{approvals::DecisionStatus, tool_calls::ToolCallVerdict};

use super::{
    asks::stand_in::{Asked, Scripted, approval},
    updates::Delivery,
    *,
};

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
    AwaitDue,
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
    fn await_due(&self) -> BoxFuture<'_, ()> {
        let _ = self.calls.send(Call::AwaitDue);
        let left = !self.waiting.lock().unwrap().is_empty();
        Box::pin(async move {
            if !left {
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
    client_opened_with(directory, Some("Go"), waiting, Scripted::new().0)
}

/// A client as [`client`] makes it, whose first prompt is `prompt` and
/// whose agent's requests `asks` decides.
fn client_opened_with(
    directory: &tempfile::TempDir,
    prompt: Option<&str>,
    waiting: Vec<Option<&'static str>>,
    asks: Scripted,
) -> (
    Client,
    FakeAgent,
    UnboundedReceiver<(Report, std::time::SystemTime)>,
    UnboundedReceiver<Call>,
) {
    let opening = Opening {
        sessions: directory.path().join("sessions"),
        directories: Vec::new(),
        mcp_servers: Vec::new(),
        instructions: String::new(),
        prompt: prompt.map(str::to_owned),
        origin: crate::launch::SessionOrigin::New,
        model: Default::default(),
    };
    client_serving(directory, &opening, waiting, asks)
}

/// A client as [`client`] makes it, serving `opening`.
fn client_serving(
    directory: &tempfile::TempDir,
    opening: &Opening,
    waiting: Vec<Option<&'static str>>,
    asks: Scripted,
) -> (
    Client,
    FakeAgent,
    UnboundedReceiver<(Report, std::time::SystemTime)>,
    UnboundedReceiver<Call>,
) {
    let (to_agent, agent_reads) = tokio::io::duplex(1 << 16);
    let (agent_writes, from_agent) = tokio::io::duplex(1 << 16);
    let (reports, received) = Reports::to_test();
    let (calls, asked) = tokio::sync::mpsc::unbounded_channel();
    let turn = Arc::new(OnceLock::new());
    let updates = FakeUpdates {
        waiting: Mutex::new(waiting.into()),
        calls,
        turn: turn.clone(),
    };
    let serving = Serving::new(
        opening,
        directory.path(),
        reports,
        Box::new(updates),
        Arc::new(asks),
    );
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
async fn a_cancel_answers_the_permission_request_its_turn_left_waiting() {
    let directory = tempfile::tempdir().unwrap();
    let pending = approval(DecisionStatus::Pending);
    let (asks, mut decided) = Scripted::new();
    let asks = asks.with_verdicts([ToolCallVerdict::Pending(Box::new(pending.clone()))]);
    let (client, mut agent, mut reports, _asked) =
        client_opened_with(&directory, Some("Go"), Vec::new(), asks);
    let prompt = agent.take_first_prompt().await;
    turn_is(&client, true).await;
    let options = json!([{"optionId": "once", "name": "Once", "kind": "allow_once"}]);
    agent
        .write(
            json!({"jsonrpc": "2.0", "id": 90, "method": "session/request_permission",
            "params": {"sessionId": "s1", "options": options,
                "toolCall": {"toolCallId": "t1", "title": "Run tests"}}}),
        )
        .await;
    let waiting = loop {
        match reports.recv().await.map(|(report, _)| report) {
            Some(Report::Session(_) | Report::State(AgentState::Working)) => {}
            other => break other,
        }
    };
    assert_eq!(waiting, Some(Report::State(AgentState::Waiting)));
    let asked = decided.recv().await;
    assert_eq!(asked, Some(Asked::ToolCall("t1".into())));

    client.cancel_turn();
    let mut sent = Vec::new();
    for _ in 0..2 {
        sent.push(agent.read().await.expect("the client sent nothing"));
    }
    let answer = (sent.iter()).find(|message| message["id"] == 90);
    assert_eq!(
        answer.map(|answer| answer["result"]["outcome"].clone()),
        Some(json!({"outcome": "cancelled"})),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|message| message["method"] == "session/cancel"),
        "{sent:?}"
    );
    agent
        .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
            "result": {"stopReason": "cancelled"}}))
        .await;
    turn_is(&client, false).await;
    client.end().await;
    assert_eq!(made(&mut reports), []);
    let withdrawn = std::iter::from_fn(|| decided.try_recv().ok()).last();
    assert_eq!(withdrawn, Some(Asked::Withdraw(pending.number)));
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
    end_turn(&mut agent, &next).await;
    let expected = [
        Call::AwaitDue,
        Call::Take { during_turn: false },
        Call::Acknowledged(comment),
        Call::AwaitDue,
    ];
    assert_eq!(calls(&mut asked, 4).await, expected);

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

// The paused clock passes the wait after the wake that finds nothing.
#[tokio::test(start_paused = true)]
async fn a_wake_with_nothing_to_take_looks_again() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, _reports, mut asked) = client(&directory, vec![None, Some("Later")]);
    let first = agent.take_first_prompt().await;
    end_turn(&mut agent, &first).await;

    let next = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&next), "Later");
    let expected = [
        Call::AwaitDue,
        Call::Take { during_turn: false },
        Call::AwaitDue,
        Call::Take { during_turn: false },
    ];
    assert_eq!(calls(&mut asked, 4).await, expected);
    end_turn(&mut agent, &next).await;
    turn_is(&client, false).await;
    client.end().await;
}

#[tokio::test]
async fn a_session_without_a_first_prompt_idles_until_its_updates_start_a_turn() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut agent, mut reports, _asked) =
        client_opened_with(&directory, None, vec![Some("A message")], Scripted::new().0);
    let capabilities = json!({"protocolVersion": 1, "agentCapabilities": {}});
    agent.answer("initialize", capabilities).await;
    agent
        .answer("session/new", json!({"sessionId": "s1"}))
        .await;

    let prompt = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&prompt), "A message");
    end_turn(&mut agent, &prompt).await;
    turn_is(&client, false).await;
    client.end().await;
    let expected = [Report::State(AgentState::Idle), Report::TurnEnded(None)];
    assert_eq!(made(&mut reports), expected);
}

/// A select option of `category` whose values are `values`.
fn select_option(id: &str, category: &str, values: &[&str]) -> Value {
    let options: Vec<Value> = (values.iter())
        .map(|value| json!({"value": value, "name": value}))
        .collect();
    json!({"id": id, "name": id, "type": "select", "category": category,
        "currentValue": values[0], "options": options})
}

#[tokio::test]
async fn effort_is_chosen_among_the_options_the_model_brings() {
    let directory = tempfile::tempdir().unwrap();
    let opening = Opening {
        sessions: directory.path().join("sessions"),
        directories: Vec::new(),
        mcp_servers: Vec::new(),
        instructions: String::new(),
        prompt: Some("Go".to_owned()),
        origin: crate::launch::SessionOrigin::New,
        model: shoal_protocol::agent::ModelChoice {
            model: Some("big".into()),
            effort: Some("high".into()),
        },
    };
    let (client, mut agent, _reports, _asked) =
        client_serving(&directory, &opening, Vec::new(), Scripted::new().0);
    let capabilities = json!({"protocolVersion": 1, "agentCapabilities": {}});
    agent.answer("initialize", capabilities).await;
    let model = select_option("model", "model", &["small", "big"]);
    let started = json!({"sessionId": "s1", "configOptions": [model.clone()]});
    agent.answer("session/new", started).await;
    let effort = select_option("effort", "thought_level", &["low", "high"]);
    let switched = json!({"configOptions": [model, effort]});
    let set_model = agent.answer("session/set_config_option", switched).await;
    assert_eq!(set_model["params"]["value"], "big", "{set_model}");
    let set_effort = agent
        .answer("session/set_config_option", json!({"configOptions": []}))
        .await;
    assert_eq!(
        (
            &set_effort["params"]["configId"],
            &set_effort["params"]["value"]
        ),
        (&json!("effort"), &json!("high")),
        "{set_effort}"
    );
    let prompt = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&prompt), "Go");
    end_turn(&mut agent, &prompt).await;
    turn_is(&client, false).await;
    client.end().await;
}

#[tokio::test]
async fn updates_whose_prompt_the_agent_never_answered_stay_unread() {
    let directory = tempfile::tempdir().unwrap();
    let (_client, mut agent, _reports, mut asked) = client(&directory, vec![Some("A comment")]);
    let first = agent.take_first_prompt().await;
    end_turn(&mut agent, &first).await;
    let next = agent.read().await.expect("the client sent no prompt");
    assert_eq!(prompt_text(&next), "A comment");

    drop(agent);
    let expected = [
        Call::AwaitDue,
        Call::Take { during_turn: false },
        Call::AwaitDue,
    ];
    assert_eq!(calls(&mut asked, 3).await, expected);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_daemon_answers_withdraws_what_it_opens() {
    let directory = tempfile::tempdir().unwrap();
    let pending = approval(DecisionStatus::Pending);
    let (asks, mut decided) = Scripted::new();
    let late = ToolCallVerdict::Pending(Box::new(pending.clone()));
    let asks = asks.with_late_verdict(std::time::Duration::from_secs(600), late);
    let (client, mut agent, _reports, _asked) =
        client_opened_with(&directory, Some("Go"), Vec::new(), asks);
    let prompt = agent.take_first_prompt().await;
    turn_is(&client, true).await;
    let options = json!([{"optionId": "once", "name": "Once", "kind": "allow_once"}]);
    agent
        .write(
            json!({"jsonrpc": "2.0", "id": 90, "method": "session/request_permission",
            "params": {"sessionId": "s1", "options": options,
                "toolCall": {"toolCallId": "t1", "title": "Run tests"}}}),
        )
        .await;
    let asked = decided.recv().await;
    assert_eq!(asked, Some(Asked::ToolCall("t1".into())));

    // The agent ends its turn at the cancel, before the daemon answers.
    let ending = async {
        loop {
            let message = agent.read().await.expect("the client sent no cancel");
            if message["method"] == "session/cancel" {
                break;
            }
        }
        agent
            .write(json!({"jsonrpc": "2.0", "id": prompt["id"],
                "result": {"stopReason": "cancelled"}}))
            .await;
    };
    tokio::join!(client.end(), ending);
    let withdrawn = std::iter::from_fn(|| decided.try_recv().ok()).last();
    assert_eq!(withdrawn, Some(Asked::Withdraw(pending.number)));
}

#[tokio::test]
async fn settling_after_the_agent_exits_withdraws_what_its_requests_wait_for() {
    let directory = tempfile::tempdir().unwrap();
    let pending = approval(DecisionStatus::Pending);
    let (asks, mut decided) = Scripted::new();
    let asks = asks.with_verdicts([ToolCallVerdict::Pending(Box::new(pending.clone()))]);
    let (client, mut agent, _reports, _asked) =
        client_opened_with(&directory, Some("Go"), Vec::new(), asks);
    let _prompt = agent.take_first_prompt().await;
    let options = json!([{"optionId": "once", "name": "Once", "kind": "allow_once"}]);
    agent
        .write(
            json!({"jsonrpc": "2.0", "id": 90, "method": "session/request_permission",
            "params": {"sessionId": "s1", "options": options,
                "toolCall": {"toolCallId": "t1", "title": "Run tests"}}}),
        )
        .await;
    let asked = decided.recv().await;
    assert_eq!(asked, Some(Asked::ToolCall("t1".into())));

    drop(agent);
    client.settle().await;
    let withdrawn = std::iter::from_fn(|| decided.try_recv().ok()).last();
    assert_eq!(withdrawn, Some(Asked::Withdraw(pending.number)));
}
