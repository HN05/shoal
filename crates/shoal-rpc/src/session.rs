//! One client's connection: it initializes once, then sends requests that
//! run concurrently, each answered once, while subscriptions send their
//! updates as notifications. Ending the input ends the session.
use std::{
    collections::{BTreeMap, HashMap},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use futures_util::{FutureExt, future::BoxFuture};
use serde_json::{Map, Value};
use shoal_client::connection::Daemon;
use tokio::{
    io::{AsyncRead, AsyncWrite, BufReader},
    sync::{Semaphore, mpsc, oneshot},
    task::JoinSet,
};

use crate::{
    PROTOCOL,
    catalog::Catalog,
    declaration::{Effect, Method, Visit},
    failures::{Details, Failure, SessionCode},
    framing,
    lifecycle::{Initialize, Initialized},
    messages::{ErrorObject, Id, Incoming, Outcome, Outgoing, Params, codes},
};

mod subscriptions;

pub(crate) use subscriptions::Subscriptions;

pub const INITIALIZE: &str = "shoal/initialize";

const CANCEL_REQUEST: &str = "$/cancelRequest";

/// The most calls of one connection that run at once; later ones wait
/// their turn, and a cancellation while they wait drops them unsent.
const MAX_RUNNING_CALLS: usize = 16;

/// What a method's handler reaches: the daemon, as the caller, and its
/// connection.
pub struct Context<D> {
    pub daemon: D,
    connection: Arc<Connection>,
    replied: Mutex<Option<oneshot::Receiver<()>>>,
}

impl<D> Context<D> {
    pub(crate) fn subscriptions(&self) -> &Subscriptions {
        &self.connection.subscriptions
    }

    pub(crate) fn connection(&self) -> Arc<Connection> {
        self.connection.clone()
    }

    /// The directory the client runs in, which `.` and the other selectors
    /// of the current space name a space by.
    pub(crate) fn directory(&self) -> Option<&Path> {
        self.connection.local.directory.as_deref()
    }

    /// Whether the client acts in a space of its own.
    pub(crate) fn in_own_space(&self) -> bool {
        self.connection.local.in_own_space
    }

    /// The client's environment, without secrets, which an approval it
    /// gives runs the approved command with.
    pub(crate) fn env(&self) -> &BTreeMap<String, String> {
        &self.connection.local.env
    }

    /// What resolves once the call's reply is on its way, so that what the
    /// call starts sends nothing before it; an error once the call ended
    /// without one, as a cancelled call does.
    pub(crate) fn after_reply(&self) -> oneshot::Receiver<()> {
        let mut replied = self.replied.lock().unwrap_or_else(PoisonError::into_inner);
        replied.take().expect("a call waits for its reply once")
    }
}

/// Where the client runs, which a call reads in place of the daemon's
/// process: its working directory, if it has one, and its environment
/// without secrets.
#[derive(Debug, Clone, Default)]
pub struct Local {
    pub directory: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    /// Whether the client acts in a space of its own, as a scoped process
    /// or its chat's agent does, whose alerts are its own and whose alerts
    /// go up.
    pub in_own_space: bool,
}

/// What every call of a connection shares.
pub(crate) struct Connection {
    outgoing: mpsc::UnboundedSender<Outgoing>,
    local: Local,
    pub(crate) catalog: Arc<Catalog>,
    subscriptions: Subscriptions,
}

impl Connection {
    /// Queue `message`, which goes out after everything queued before it.
    /// A client that stopped reading gets nothing more.
    fn send(&self, message: Outgoing) {
        let _ = self.outgoing.send(message);
    }

    /// The notification `name` with `params`, in the public representation.
    pub(crate) fn notification(
        &self,
        name: &'static str,
        params: &impl serde::Serialize,
    ) -> Outgoing {
        let mut params = serde_json::to_value(params).unwrap_or(Value::Null);
        if let Some(entry) = self.catalog.notification(name) {
            self.catalog
                .definitions()
                .to_public(&mut params, &entry.params);
        }
        Outgoing::notification(name, params)
    }

    pub(crate) fn failure(&self, error: &anyhow::Error) -> ErrorObject {
        self.error(Failure::of(error), format!("{error:#}"))
    }

    fn error(&self, failure: Failure, message: impl Into<String>) -> ErrorObject {
        let mut data = serde_json::to_value(failure).unwrap_or(Value::Null);
        self.catalog
            .definitions()
            .to_public(&mut data, &self.catalog.failure);
        ErrorObject {
            code: codes::SHOAL_FAILURE,
            message: message.into(),
            data: Some(data),
        }
    }
}

type Handler<D> =
    fn(Context<D>, Value) -> Result<BoxFuture<'static, anyhow::Result<Value>>, serde_json::Error>;

struct Dispatch<D>(HashMap<&'static str, Handler<D>>);

impl<D: Daemon + Clone + Send + Sync + 'static> Visit for Dispatch<D> {
    fn declared<M: crate::declaration::Declaration>(&mut self) {}

    fn method<M: Method>(&mut self) {
        self.0.insert(M::NAME, handle::<M, D>);
    }
}

fn handle<M: Method, D: Daemon + Clone + Send + Sync + 'static>(
    context: Context<D>,
    params: Value,
) -> Result<BoxFuture<'static, anyhow::Result<Value>>, serde_json::Error> {
    let params: M = serde_json::from_value(params)?;
    Ok(Box::pin(async move {
        let result = params.call(&context).await?;
        Ok(serde_json::to_value(result)?)
    }))
}

/// A request that has not been answered yet.
struct Pending {
    /// Tells this request from a later one that reuses its ID.
    serial: u64,
    /// Cancels it; none once cancelled.
    cancel: Option<oneshot::Sender<()>>,
}

type PendingCalls = Arc<Mutex<HashMap<Id, Pending>>>;

/// Serve the public methods to the client that writes `input` and reads
/// `output`, as the caller `daemon` connects as, until `input` ends.
/// `release` is the Shoal release that `shoal/initialize` reports.
pub async fn serve<D>(
    daemon: D,
    release: &str,
    local: Local,
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin + Send + 'static,
) -> anyhow::Result<()>
where
    D: Daemon + Clone + Send + Sync + 'static,
{
    let (outgoing, queued) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_messages(queued, output));
    let mut dispatch = Dispatch(HashMap::new());
    crate::methods::each(&mut dispatch);
    let connection = Arc::new(Connection {
        outgoing,
        local,
        catalog: Arc::new(Catalog::build()),
        subscriptions: Subscriptions::default(),
    });
    let mut session = Session {
        daemon,
        release: release.to_owned(),
        connection,
        dispatch,
        initialized: false,
        pending: PendingCalls::default(),
        serial: 0,
        calls: JoinSet::new(),
        running: Arc::new(Semaphore::new(MAX_RUNNING_CALLS)),
    };
    let mut input = BufReader::new(input);
    loop {
        match framing::read_frame(&mut input).await {
            Ok(Some(body)) => session.receive(&body),
            Ok(None) => break,
            Err(error) => {
                let error = ErrorObject::new(codes::PARSE_ERROR, error.to_string());
                session.connection.send(Outgoing::error(None, error));
                break;
            }
        }
        while session.calls.try_join_next().is_some() {}
    }
    session.close().await;
    writer.await?
}

async fn write_messages(
    mut queued: mpsc::UnboundedReceiver<Outgoing>,
    mut output: impl AsyncWrite + Unpin,
) -> anyhow::Result<()> {
    while let Some(message) = queued.recv().await {
        let body = serde_json::to_vec(&message)?;
        framing::write_frame(&mut output, &body).await?;
    }
    Ok(())
}

struct Session<D> {
    daemon: D,
    release: String,
    connection: Arc<Connection>,
    dispatch: Dispatch<D>,
    initialized: bool,
    pending: PendingCalls,
    serial: u64,
    calls: JoinSet<()>,
    running: Arc<Semaphore>,
}

impl<D: Daemon + Clone + Send + Sync + 'static> Session<D> {
    fn receive(&mut self, body: &[u8]) {
        let message = match serde_json::from_slice::<Value>(body) {
            Ok(message) => message,
            Err(error) => {
                let error = ErrorObject::new(codes::PARSE_ERROR, format!("invalid JSON: {error}"));
                return self.connection.send(Outgoing::error(None, error));
            }
        };
        match Incoming::classify(message) {
            Incoming::Request { id, method, params } => self.request(id, &method, params),
            Incoming::Notification { method, params } if method == CANCEL_REQUEST => {
                self.cancel(params);
            }
            Incoming::Notification { .. } | Incoming::Response => {}
            Incoming::Invalid { id, reason } => {
                let error = ErrorObject::new(codes::INVALID_REQUEST, reason);
                self.connection.send(Outgoing::error(id, error));
            }
        }
    }

    fn request(&mut self, id: Id, method: &str, params: Params) {
        if let Err(error) = self.dispatch_request(&id, method, params) {
            self.connection.send(Outgoing::error(Some(id), error));
        }
    }

    fn dispatch_request(
        &mut self,
        id: &Id,
        method: &str,
        params: Params,
    ) -> Result<(), ErrorObject> {
        let params = match params {
            Params::Named(params) => params,
            Params::Other => {
                let message = "pass parameters by name, as an object";
                return Err(ErrorObject::new(codes::INVALID_PARAMS, message));
            }
        };
        if method == INITIALIZE {
            let initialized = self.initialize(params)?;
            let result = serde_json::to_value(initialized).unwrap_or(Value::Null);
            let response = Outgoing::response(Some(id.clone()), Outcome::Result(result));
            self.connection.send(response);
            return Ok(());
        }
        if !self.initialized {
            let message = format!("send {INITIALIZE} before any other request");
            let failure = Failure::new(SessionCode::NotInitialized.as_str(), None);
            let mut error = self.connection.error(failure, message);
            error.code = codes::SERVER_NOT_INITIALIZED;
            return Err(error);
        }
        let (Some(handler), Some(entry)) = (
            self.dispatch.0.get(method),
            self.connection.catalog.method(method),
        ) else {
            let message = format!("Shoal has no method {method}");
            return Err(ErrorObject::new(codes::METHOD_NOT_FOUND, message));
        };
        let (name, effect) = (entry.name, entry.effect);
        let mut params = Value::Object(params);
        (self.connection.catalog.definitions()).to_internal(&mut params, &entry.params);
        let (replied, after_reply) = oneshot::channel();
        let context = Context {
            daemon: self.daemon.clone(),
            connection: self.connection.clone(),
            replied: Mutex::new(Some(after_reply)),
        };
        let future = handler(context, params)
            .map_err(|error| ErrorObject::new(codes::INVALID_PARAMS, error.to_string()))?;
        let (serial, cancelled) = self.track(id)?;
        let call = Call {
            id: id.clone(),
            serial,
            method: name,
            effect,
            connection: self.connection.clone(),
            pending: self.pending.clone(),
        };
        let running = self.running.clone();
        self.calls
            .spawn(call.run(future, running, cancelled, replied));
        Ok(())
    }

    /// Record the request `id` as pending; what cancels it.
    fn track(&mut self, id: &Id) -> Result<(u64, oneshot::Receiver<()>), ErrorObject> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if pending.contains_key(id) {
            let message = "a pending request has this ID; give each request its own";
            return Err(ErrorObject::new(codes::INVALID_REQUEST, message));
        }
        self.serial += 1;
        let (cancel, cancelled) = oneshot::channel();
        let entry = Pending {
            serial: self.serial,
            cancel: Some(cancel),
        };
        pending.insert(id.clone(), entry);
        Ok((self.serial, cancelled))
    }

    fn initialize(&mut self, params: Map<String, Value>) -> Result<Initialized, ErrorObject> {
        if self.initialized {
            let message = "this connection is initialized; open another to initialize again";
            let failure = Failure::new(SessionCode::AlreadyInitialized.as_str(), None);
            let mut error = self.connection.error(failure, message);
            error.code = codes::INVALID_REQUEST;
            return Err(error);
        }
        let initialize: Initialize = serde_json::from_value(Value::Object(params))
            .map_err(|error| ErrorObject::new(codes::INVALID_PARAMS, error.to_string()))?;
        if initialize.protocol != PROTOCOL {
            let message = format!(
                "{} speaks Shoal's public protocol {}, and Shoal {} serves {PROTOCOL}; \
                 use bindings for protocol {PROTOCOL}, or a Shoal release that serves {}",
                initialize.client, initialize.protocol, self.release, initialize.protocol,
            );
            let details = Details::ProtocolMismatch {
                client: initialize.protocol,
                server: PROTOCOL.into(),
            };
            let failure = Failure::new(SessionCode::ProtocolMismatch.as_str(), Some(details));
            return Err(self.connection.error(failure, message));
        }
        self.initialized = true;
        Ok(Initialized {
            protocol: PROTOCOL.into(),
            version: self.release.clone(),
        })
    }

    /// Cancel the pending request `params` names; any other ID is ignored.
    fn cancel(&self, params: Params) {
        let Params::Named(params) = params else {
            return;
        };
        let Some(Ok(id)) = params.get("id").cloned().map(serde_json::from_value::<Id>) else {
            return;
        };
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cancel) = pending
            .get_mut(&id)
            .and_then(|pending| pending.cancel.take())
        {
            let _ = cancel.send(());
        }
    }

    /// Cancel every pending call that may still stop, and end every
    /// subscription once the calls ended; calls that write run to their
    /// end. A subscribe call that completes despite its cancellation starts
    /// its subscription before the subscriptions end.
    async fn close(mut self) {
        {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            for cancel in pending
                .values_mut()
                .filter_map(|pending| pending.cancel.take())
            {
                let _ = cancel.send(());
            }
        }
        while self.calls.join_next().await.is_some() {}
        self.connection.subscriptions.close().await;
    }
}

/// A dispatched request.
struct Call {
    id: Id,
    serial: u64,
    method: &'static str,
    effect: Effect,
    connection: Arc<Connection>,
    pending: PendingCalls,
}

impl Call {
    /// Run `future` once a running slot is free, and answer the request
    /// once: with its outcome, or as cancelled where `cancelled` resolves
    /// first while it waits or reads. What a successful call started may
    /// send once the reply is queued.
    async fn run(
        self,
        future: BoxFuture<'static, anyhow::Result<Value>>,
        running: Arc<Semaphore>,
        mut cancelled: oneshot::Receiver<()>,
        replied: oneshot::Sender<()>,
    ) {
        let outcome = async {
            let _slot = tokio::select! {
                biased;
                _ = &mut cancelled => return None,
                slot = running.acquire_owned() => slot,
            };
            match self.effect {
                Effect::Read => tokio::select! {
                    biased;
                    outcome = future => Some(outcome),
                    _ = &mut cancelled => None,
                },
                Effect::Write => Some(future.await),
            }
        };
        let outcome = AssertUnwindSafe(outcome).catch_unwind().await;
        self.finish();
        let succeeded = matches!(outcome, Ok(Some(Ok(_))));
        let outcome = match outcome {
            Ok(Some(Ok(mut result))) => {
                if let Some(entry) = self.connection.catalog.method(self.method) {
                    (self.connection.catalog.definitions()).to_public(&mut result, &entry.result);
                }
                Outcome::Result(result)
            }
            Ok(Some(Err(error))) => Outcome::Error(self.connection.failure(&error)),
            Ok(None) => Outcome::Error(ErrorObject::new(
                codes::REQUEST_CANCELLED,
                "the request was cancelled",
            )),
            Err(_) => Outcome::Error(ErrorObject::new(
                codes::INTERNAL_ERROR,
                format!("{} panicked", self.method),
            )),
        };
        self.connection
            .send(Outgoing::response(Some(self.id), outcome));
        if succeeded {
            let _ = replied.send(());
        }
    }

    /// Forget the request, unless a later one took its ID.
    fn finish(&self) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if pending
            .get(&self.id)
            .is_some_and(|pending| pending.serial == self.serial)
        {
            pending.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests;
