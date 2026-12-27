use shoal_core::test_support::stalls::guard;
use std::collections::VecDeque;

use serde_json::{Value, json};
use shoal_client::connection::Connector;
use shoal_protocol::paths::Paths;
use tokio::{
    io::{AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf},
    task::JoinHandle,
};

use super::*;

mod coverage;
mod daemon;

const RELEASE: &str = "0.28.4";

/// The codes any call may fail with, which no method declares: the
/// session's own, a wait for approval or the hub, a failure without a more
/// specific code and the daemon's states between releases.
const UNDECLARED: &[&str] = &[
    crate::failures::APPROVAL_PENDING,
    crate::failures::HELD,
    "approval_denied",
    "operation_failed",
    "invalid_request",
    "protocol_mismatch",
    "updating",
    "update_held_by_rollout",
    "exiting",
    "starting",
];

/// Fail where `response` refuses `method` with a code the method does not
/// declare in its `x-shoal-errors`.
fn declares_refusal(method: &str, response: &Value) {
    let Some(code) = response["error"]["data"]["code"].as_str() else {
        return;
    };
    let catalog = Catalog::build();
    let Some(entry) = catalog.method(method) else {
        return;
    };
    let session = SessionCode::ALL.iter().map(|code| code.as_str());
    let declared = entry.errors.iter().any(|error| error.to_string() == code);
    assert!(
        declared || UNDECLARED.contains(&code) || session.clone().any(|known| known == code),
        "{method} refused with {code}, which it does not declare: {response}"
    );
}

/// A client of one session, which reads its responses and notifications
/// in the order the session sent them.
struct Client {
    input: WriteHalf<DuplexStream>,
    output: BufReader<ReadHalf<DuplexStream>>,
    server: JoinHandle<anyhow::Result<()>>,
    /// Notifications read while waiting for a response.
    notifications: VecDeque<Value>,
    /// Responses read while waiting for another response or a
    /// notification.
    responses: Vec<Value>,
    last: i64,
}

impl Client {
    fn connect(connector: Connector) -> Self {
        Self::connect_in(connector, None)
    }

    /// A client that runs in `directory`.
    fn connect_in(connector: Connector, directory: Option<std::path::PathBuf>) -> Self {
        let local = Local {
            directory,
            ..Local::default()
        };
        Self::connect_with(connector, local)
    }

    /// A client that runs where `local` says.
    fn connect_with(connector: Connector, local: Local) -> Self {
        let (client, server) = tokio::io::duplex(1024 * 1024);
        let (reads, writes) = tokio::io::split(server);
        let server = tokio::spawn(serve(connector, RELEASE, local, reads, writes));
        let (output, input) = tokio::io::split(client);
        Self {
            input,
            output: BufReader::new(output),
            server,
            notifications: VecDeque::new(),
            responses: Vec::new(),
            last: 0,
        }
    }

    /// A connection to a daemon that never answers, for what the session
    /// decides itself.
    fn unconnected() -> Self {
        let paths = Paths::for_test(std::env::temp_dir().join("shoal-rpc-unconnected"));
        Self::connect(Connector { paths, scope: None })
    }

    async fn send(&mut self, message: Value) {
        let body = serde_json::to_vec(&message).unwrap();
        framing::write_frame(&mut self.input, &body).await.unwrap();
    }

    async fn send_raw(&mut self, body: &[u8]) {
        framing::write_frame(&mut self.input, body).await.unwrap();
    }

    async fn receive(&mut self) -> Value {
        let frame = guard("the next frame", framing::read_frame(&mut self.output));
        let body = frame.await.unwrap().expect("the session ended");
        serde_json::from_slice(&body).unwrap()
    }

    /// Send the request `method` with `params`; its ID.
    async fn request(&mut self, method: &str, params: Value) -> i64 {
        self.last += 1;
        let id = self.last;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(request).await;
        id
    }

    /// The response to the request `id`, keeping other messages that came
    /// first.
    async fn response(&mut self, id: i64) -> Value {
        let answers = |message: &Value| message["id"] == json!(id);
        if let Some(index) = self.responses.iter().position(answers) {
            return self.responses.swap_remove(index);
        }
        loop {
            let message = self.receive().await;
            if answers(&message) {
                return message;
            }
            self.keep(message);
        }
    }

    fn keep(&mut self, message: Value) {
        match message.get("id") {
            Some(_) => self.responses.push(message),
            None => self.notifications.push_back(message),
        }
    }

    /// The response to `method`, whose refusal it checks the method
    /// declares.
    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.request(method, params).await;
        let response = self.response(id).await;
        declares_refusal(method, &response);
        response
    }

    async fn result(&mut self, method: &str, params: Value) -> Value {
        let response = self.call(method, params).await;
        match response.get("result") {
            Some(result) => result.clone(),
            None => panic!("{method} failed: {response}"),
        }
    }

    async fn initialize(&mut self) {
        let params = json!({"protocol": crate::PROTOCOL, "client": "tests"});
        self.result(INITIALIZE, params).await;
    }

    async fn cancel(&mut self, id: i64) {
        let cancel = json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": id}});
        self.send(cancel).await;
    }

    /// End the input, as a client that exits does; what the session sent
    /// after.
    async fn disconnect(mut self) -> Vec<Value> {
        self.input.shutdown().await.unwrap();
        let mut sent = Vec::new();
        while let Some(body) = framing::read_frame(&mut self.output).await.unwrap() {
            sent.push(serde_json::from_slice(&body).unwrap());
        }
        guard("the server's end", self.server)
            .await
            .unwrap()
            .unwrap();
        sent
    }
}

fn error_code(response: &Value) -> (i64, Option<&str>) {
    let error = &response["error"];
    let code = error["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("no error: {response}"));
    (code, error["data"]["code"].as_str())
}

#[tokio::test]
async fn initialize_reports_the_protocol_and_release() {
    let mut client = Client::unconnected();
    let params = json!({"protocol": crate::PROTOCOL, "client": "shoal.lua"});

    let result = client.result(INITIALIZE, params).await;

    assert_eq!(
        result,
        json!({"protocol": crate::PROTOCOL, "version": RELEASE})
    );
}

#[tokio::test]
async fn refuses_requests_before_initialize() {
    let mut client = Client::unconnected();

    let response = client.call("shoal/spaces/list", json!({})).await;

    assert_eq!(
        error_code(&response),
        (codes::SERVER_NOT_INITIALIZED, Some("not_initialized"))
    );
}

#[tokio::test]
async fn refuses_a_second_initialize() {
    let mut client = Client::unconnected();
    client.initialize().await;

    let params = json!({"protocol": crate::PROTOCOL, "client": "tests"});
    let response = client.call(INITIALIZE, params).await;

    assert_eq!(
        error_code(&response),
        (codes::INVALID_REQUEST, Some("already_initialized"))
    );
}

#[tokio::test]
async fn refuses_another_protocol_naming_both_and_stays_uninitialized() {
    let mut client = Client::unconnected();

    let params = json!({"protocol": "9.9", "client": "shoal.lua"});
    let mismatch = client.call(INITIALIZE, params).await;
    let later = client.call("shoal/spaces/list", json!({})).await;

    assert_eq!(
        error_code(&mismatch),
        (codes::SHOAL_FAILURE, Some("protocol_mismatch"))
    );
    assert_eq!(
        mismatch["error"]["data"]["details"],
        json!({"kind": "protocol_mismatch", "client": "9.9", "server": crate::PROTOCOL})
    );
    let message = mismatch["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("9.9") && message.contains(crate::PROTOCOL),
        "{message}"
    );
    assert_eq!(error_code(&later).0, codes::SERVER_NOT_INITIALIZED);
}

#[tokio::test]
async fn answers_mistakes_with_standard_errors() {
    let mut client = Client::unconnected();
    client.initialize().await;

    let unknown = client.call("shoal/spaces/destroy", json!({})).await;
    let invalid = client
        .call("shoal/spaces/status", json!({"space": true}))
        .await;
    let unexpected = client
        .call("shoal/agents/list", json!({"verbose": true}))
        .await;
    client
        .send(json!({"jsonrpc": "2.0", "id": 90, "method": "shoal/agents/list", "params": ["s1"]}))
        .await;
    let positional = client.response(90).await;
    client
        .send(json!({"id": 91, "method": "shoal/agents/list"}))
        .await;
    let without_version = client.response(91).await;
    client.send_raw(b"{not json").await;
    let unparsed = client.receive().await;

    assert_eq!(error_code(&unknown).0, codes::METHOD_NOT_FOUND);
    assert_eq!(error_code(&invalid).0, codes::INVALID_PARAMS);
    assert_eq!(error_code(&unexpected).0, codes::INVALID_PARAMS);
    assert_eq!(error_code(&positional).0, codes::INVALID_PARAMS);
    assert_eq!(error_code(&without_version).0, codes::INVALID_REQUEST);
    assert_eq!(error_code(&unparsed).0, codes::PARSE_ERROR);
    assert_eq!(unparsed["id"], Value::Null);
}

#[tokio::test]
async fn ignores_cancelling_an_unknown_request_and_other_notifications() {
    let mut client = Client::unconnected();
    client.initialize().await;

    client.cancel(41).await;
    client
        .send(json!({"jsonrpc": "2.0", "method": "$/setTrace", "params": {}}))
        .await;
    let response = client
        .call(
            INITIALIZE,
            json!({"protocol": crate::PROTOCOL, "client": "t"}),
        )
        .await;

    assert_eq!(response["id"], json!(client.last), "{response}");
}

#[tokio::test]
async fn a_malformed_frame_ends_the_session_with_a_parse_error() {
    let mut client = Client::unconnected();
    tokio::io::AsyncWriteExt::write_all(&mut client.input, b"Content-Length: x\r\n\r\n")
        .await
        .unwrap();

    let sent = client.disconnect().await;

    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(error_code(&sent[0]).0, codes::PARSE_ERROR);
}

/// A call of the method `method` on a connection whose messages
/// `outgoing` receives.
fn call(effect: Effect) -> (Call, mpsc::UnboundedReceiver<Outgoing>) {
    let (sender, outgoing) = mpsc::unbounded_channel();
    let connection = Arc::new(Connection {
        outgoing: sender,
        local: Local::default(),
        catalog: Arc::new(Catalog::build()),
        subscriptions: Subscriptions::default(),
    });
    let call = Call {
        id: Id::Number(1),
        serial: 1,
        method: "test/call",
        effect,
        connection,
        pending: PendingCalls::default(),
    };
    (call, outgoing)
}

fn outcome(message: Outgoing) -> Outcome {
    match message {
        Outgoing::Response { outcome, .. } => outcome,
        Outgoing::Notification { .. } => panic!("expected a response"),
    }
}

fn cancelled(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Error(error) if error.code == codes::REQUEST_CANCELLED)
}

#[tokio::test]
async fn a_queued_call_cancelled_before_its_turn_never_runs() {
    let (call, mut outgoing) = call(Effect::Write);
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let running = ran.clone();
    let future = Box::pin(async move {
        running.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(json!(1))
    });
    let (cancel, cancelled_rx) = oneshot::channel();
    let (replied, after_reply) = oneshot::channel();
    let full = Arc::new(Semaphore::new(0));

    let task = tokio::spawn(call.run(future, full, cancelled_rx, replied));
    cancel.send(()).unwrap();
    task.await.unwrap();

    assert!(cancelled(&outcome(
        guard("the call's outcome", outgoing.recv()).await.unwrap()
    )));
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    assert!(after_reply.await.is_err());
}

#[tokio::test]
async fn a_running_read_stops_when_cancelled() {
    let (call, mut outgoing) = call(Effect::Read);
    let (started, running) = oneshot::channel();
    let (_held, release) = oneshot::channel::<()>();
    let future = Box::pin(async move {
        let _ = started.send(());
        let _ = release.await;
        Ok(json!(1))
    });
    let (cancel, cancelled_rx) = oneshot::channel();
    let (replied, _after_reply) = oneshot::channel();

    let task = tokio::spawn(call.run(future, Arc::new(Semaphore::new(1)), cancelled_rx, replied));
    running.await.unwrap();
    cancel.send(()).unwrap();
    task.await.unwrap();

    assert!(cancelled(&outcome(
        guard("the call's outcome", outgoing.recv()).await.unwrap()
    )));
}

#[tokio::test]
async fn a_running_write_answers_with_its_result_despite_cancellation() {
    let (call, mut outgoing) = call(Effect::Write);
    let (started, running) = oneshot::channel();
    let (finish, release) = oneshot::channel::<()>();
    let future = Box::pin(async move {
        let _ = started.send(());
        let _ = release.await;
        Ok(json!("written"))
    });
    let (cancel, cancelled_rx) = oneshot::channel();
    let (replied, after_reply) = oneshot::channel();

    let task = tokio::spawn(call.run(future, Arc::new(Semaphore::new(1)), cancelled_rx, replied));
    running.await.unwrap();
    cancel.send(()).unwrap();
    finish.send(()).unwrap();
    task.await.unwrap();

    assert_eq!(
        outcome(guard("the call's outcome", outgoing.recv()).await.unwrap()),
        Outcome::Result(json!("written"))
    );
    after_reply.await.unwrap();
}

async fn panics() -> anyhow::Result<Value> {
    panic!("the handler failed")
}

#[tokio::test]
async fn a_call_that_panics_answers_with_an_internal_error() {
    let (call, mut outgoing) = call(Effect::Read);
    let future = Box::pin(panics());
    let (_cancel, cancelled_rx) = oneshot::channel();
    let (replied, after_reply) = oneshot::channel();

    call.run(future, Arc::new(Semaphore::new(1)), cancelled_rx, replied)
        .await;

    let outcome = outcome(guard("the call's outcome", outgoing.recv()).await.unwrap());
    assert!(
        matches!(&outcome, Outcome::Error(error) if error.code == codes::INTERNAL_ERROR),
        "{outcome:?}"
    );
    assert!(after_reply.await.is_err());
}
