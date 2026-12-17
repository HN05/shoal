use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use backon::ExponentialBuilder;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use super::{
    ClientInfo, EventScope, Reply, Update,
    events::Event,
    model::{self, BootstrapRequest, BootstrapResult, Identity, Origin, TERMINAL_TICKETS},
    sequence::{Next, Sequence},
    wire::{self, Incoming, WelcomeClient},
};
use crate::{
    Error, Result, SessionId,
    socket::{self, Socket},
};

const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(30);
// The server closes a connection that falls 8 MiB behind. This bounds the client's own queue.
const MAX_QUEUED_UPDATES: usize = 16_384;
const BOOTSTRAP_ID: &str = "bootstrap";

/// The server forgets a dropped client after 60 seconds, so early attempts come close together.
/// Jitter spreads the clients of one server that lost it at the same time.
fn reconnect_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(50))
        .with_max_delay(Duration::from_secs(2))
        .with_jitter()
}

pub(super) struct Settings {
    pub socket: PathBuf,
    pub client: ClientInfo,
    pub scope: EventScope,
    pub terminal_tickets: bool,
}

pub(super) enum Command {
    Call {
        method: String,
        payload: Value,
        attachment: Option<Attachment>,
        reply: oneshot::Sender<Result<Reply<Value>>>,
    },
    #[cfg(feature = "test-support")]
    DropConnection,
}

#[derive(Clone)]
pub(super) enum Attachment {
    Attach(SessionId),
    Detach(SessionId),
}

#[derive(Clone, Debug)]
pub(super) enum Status {
    Connected(Identity),
    Reconnecting,
    Closed,
}

/// Sends updates to the caller and reports when the caller has fallen too far behind.
pub(super) struct Outbox {
    updates: mpsc::UnboundedSender<Update>,
    queued: Arc<AtomicUsize>,
}

pub(super) fn outbox() -> (Outbox, mpsc::UnboundedReceiver<Update>, Arc<AtomicUsize>) {
    let (updates, receiver) = mpsc::unbounded_channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let outbox = Outbox {
        updates,
        queued: queued.clone(),
    };
    (outbox, receiver, queued)
}

impl Outbox {
    #[must_use]
    fn send(&self, update: Update) -> bool {
        if self.updates.send(update).is_ok() {
            self.queued.fetch_add(1, Ordering::Relaxed);
        }
        self.queued.load(Ordering::Relaxed) <= MAX_QUEUED_UPDATES
    }
}

/// What the client keeps across its connections.
pub(super) struct Client {
    settings: Settings,
    sessions: BTreeSet<SessionId>,
    token: String,
    identity: Identity,
}

pub(super) struct Connection {
    socket: Socket,
    limit: usize,
    next_id: u64,
    pending: HashMap<String, Pending>,
    sequence: Sequence,
}

struct Pending {
    method: String,
    attachment: Option<Attachment>,
    reply: oneshot::Sender<Result<Reply<Value>>>,
}

pub(super) struct Established {
    connection: Connection,
    client: WelcomeClient,
    bootstrap: BootstrapResult,
    events: Vec<(u64, Event)>,
}

enum Ending {
    Closed,
    Lost,
}

impl Client {
    /// Starts a client from its first connection and queues the snapshot that opens its updates.
    pub(super) fn start(
        settings: Settings,
        established: Established,
        outbox: &Outbox,
    ) -> Result<(Self, Connection)> {
        let Established {
            connection,
            client,
            bootstrap,
            events,
        } = established;
        let identity = Identity {
            instance: bootstrap.server_status.instance_id.clone(),
            client: client.id,
        };
        let mut started = Self {
            settings,
            sessions: BTreeSet::new(),
            token: client.reconnect_token,
            identity,
        };
        started.publish(bootstrap, events, Origin::Connected, outbox)?;
        Ok((started, connection))
    }

    pub(super) fn identity(&self) -> &Identity {
        &self.identity
    }

    fn publish(
        &mut self,
        bootstrap: BootstrapResult,
        events: Vec<(u64, Event)>,
        origin: Origin,
        outbox: &Outbox,
    ) -> Result<()> {
        self.sessions = (bootstrap.attached_sessions.iter())
            .map(|attached| attached.session.id.clone())
            .collect();
        let _ = outbox.send(Update::Snapshot(bootstrap.snapshot(origin)?));
        for (seq, event) in events {
            self.follow(&event);
            let _ = outbox.send(Update::Event { seq, event });
        }
        Ok(())
    }

    fn follow(&mut self, event: &Event) {
        if let Event::SessionDestroyed { session } = event {
            self.sessions.remove(session);
        }
    }

    fn reconnected(&mut self, established: Established, outbox: &Outbox) -> Result<Connection> {
        let Established {
            connection,
            client,
            bootstrap,
            events,
        } = established;
        let instance = bootstrap.server_status.instance_id.clone();
        let origin = model::origin(Some(&self.identity), client.resumed, &instance);
        self.identity = Identity {
            instance,
            client: client.id,
        };
        self.token = client.reconnect_token;
        self.publish(bootstrap, events, origin, outbox)?;
        Ok(connection)
    }
}

pub(super) async fn establish(
    settings: &Settings,
    sessions: &BTreeSet<SessionId>,
    token: Option<&str>,
) -> Result<Established> {
    let mut socket = socket::open(&settings.socket, wire::PATH, wire::SUBPROTOCOL).await?;
    socket
        .send(Message::text(wire::hello(&settings.client, token)?))
        .await?;
    let text = tokio::time::timeout(WELCOME_TIMEOUT, next_text(&mut socket))
        .await
        .map_err(|_| Error::protocol("the server sent no welcome"))??;
    let welcome = wire::welcome(&text)?;
    let client = welcome
        .client
        .expect("an accepted welcome names its client");
    let mut connection = Connection {
        socket,
        limit: welcome.limits.max_message_bytes,
        next_id: 0,
        pending: HashMap::new(),
        sequence: Sequence::default(),
    };
    let (bootstrap, events) =
        tokio::time::timeout(BOOTSTRAP_TIMEOUT, connection.bootstrap(settings, sessions))
            .await
            .map_err(|_| Error::protocol("the server did not answer session.bootstrap"))??;
    Ok(Established {
        connection,
        client,
        bootstrap,
        events,
    })
}

pub(super) async fn run(
    mut client: Client,
    mut connection: Connection,
    mut commands: mpsc::UnboundedReceiver<Command>,
    outbox: Outbox,
    status: watch::Sender<Status>,
) {
    loop {
        let ending = connection.serve(&mut client, &mut commands, &outbox).await;
        connection.fail_pending();
        if let Ending::Closed = ending {
            let _ = connection.socket.close(None).await;
            status.send_replace(Status::Closed);
            return;
        }
        // Dropping the socket without a close frame keeps the client on the server for a while.
        drop(connection);
        status.send_replace(Status::Reconnecting);
        match reconnect(&mut client, &mut commands, &outbox).await {
            Ok(next) => {
                connection = next;
                status.send_replace(Status::Connected(client.identity.clone()));
            }
            Err(error) => {
                let _ = outbox.send(Update::Closed(error));
                status.send_replace(Status::Closed);
                return;
            }
        }
    }
}

async fn reconnect(
    client: &mut Client,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    outbox: &Outbox,
) -> Result<Connection> {
    let mut delays = shoal_retry::Delays::new(reconnect_delays());
    loop {
        let attempt = establish(&client.settings, &client.sessions, Some(&client.token)).await;
        match attempt.and_then(|established| client.reconnected(established, outbox)) {
            Ok(connection) => return Ok(connection),
            Err(error @ Error::Revision { .. }) => return Err(error),
            Err(_) => refuse_calls_for(delays.take(), commands).await?,
        }
    }
}

/// Answers calls with [`Error::ControlLost`] while the client waits to reconnect.
async fn refuse_calls_for(
    delay: Duration,
    commands: &mut mpsc::UnboundedReceiver<Command>,
) -> Result<()> {
    let wait = tokio::time::sleep(delay);
    tokio::pin!(wait);
    loop {
        tokio::select! {
            () = &mut wait => return Ok(()),
            command = commands.recv() => match command {
                None => return Err(Error::ControlClosed),
                Some(Command::Call { reply, .. }) => {
                    let _ = reply.send(Err(Error::ControlLost));
                }
                #[cfg(feature = "test-support")]
                Some(Command::DropConnection) => {}
            },
        }
    }
}

async fn next_text(socket: &mut Socket) -> Result<String> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => return Ok(text.to_string()),
            Some(Ok(Message::Close(frame))) => {
                return Err(Error::Closed {
                    code: frame.as_ref().map_or(1005, |frame| frame.code.into()),
                    reason: frame
                        .map(|frame| frame.reason.to_string())
                        .unwrap_or_default(),
                });
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => return Err(error.into()),
            None => return Err(Error::ControlLost),
        }
    }
}

impl Connection {
    async fn bootstrap(
        &mut self,
        settings: &Settings,
        sessions: &BTreeSet<SessionId>,
    ) -> Result<(BootstrapResult, Vec<(u64, Event)>)> {
        let sessions: Vec<SessionId> = sessions.iter().cloned().collect();
        let tickets = settings
            .terminal_tickets
            .then_some(std::slice::from_ref(&TERMINAL_TICKETS));
        let request = BootstrapRequest {
            event_scope: settings.scope,
            attach_session_ids: &sessions,
            data_tickets: tickets,
        };
        let payload = serde_json::to_value(request).map_err(Error::protocol)?;
        let text = wire::request(BOOTSTRAP_ID, "session.bootstrap", &payload, self.limit)?;
        self.socket.send(Message::text(text)).await?;
        let mut held = Vec::new();
        let response = loop {
            match serde_json::from_str(&next_text(&mut self.socket).await?) {
                Ok(Incoming::Response(response)) if response.id == BOOTSTRAP_ID => break response,
                Ok(Incoming::Event { seq, payload }) => held.push((seq, payload)),
                Ok(Incoming::Response(_) | Incoming::Unknown) => {}
                Ok(Incoming::Welcome(_)) => return Err(Error::protocol("a second welcome")),
                Err(error) => return Err(Error::protocol(error)),
            }
        };
        self.sequence.snapshot_at(response.seq);
        let bootstrap = serde_json::from_value(response.into_result("session.bootstrap")?)
            .map_err(|error| Error::protocol(format!("invalid bootstrap result: {error}")))?;
        let mut events = Vec::new();
        for (seq, payload) in held {
            match self.sequence.next(seq, payload) {
                Next::Forward(event) => events.push((seq, event)),
                Next::Skip => {}
                Next::Refresh(stale) => {
                    return Err(Error::protocol(format!(
                        "stale events during bootstrap: {stale:?}"
                    )));
                }
            }
        }
        Ok((bootstrap, events))
    }

    async fn serve(
        &mut self,
        client: &mut Client,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        outbox: &Outbox,
    ) -> Ending {
        loop {
            tokio::select! {
                message = self.socket.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        if !self.receive(&text, client, outbox) {
                            return Ending::Lost;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Ending::Lost,
                    Some(Ok(_)) => {}
                },
                command = commands.recv() => match command {
                    None => return Ending::Closed,
                    Some(Command::Call { method, payload, attachment, reply }) => {
                        if !self.send_call(method, payload, attachment, reply).await {
                            return Ending::Lost;
                        }
                    }
                    #[cfg(feature = "test-support")]
                    Some(Command::DropConnection) => return Ending::Lost,
                },
            }
        }
    }

    /// Handles one message and returns whether the client can still trust its state.
    fn receive(&mut self, text: &str, client: &mut Client, outbox: &Outbox) -> bool {
        match serde_json::from_str(text) {
            Ok(Incoming::Response(response)) => {
                if let Some(pending) = self.pending.remove(&response.id) {
                    let seq = response.seq;
                    let result = response.into_result(&pending.method);
                    if let (Ok(_), Some(attachment)) = (&result, pending.attachment) {
                        match attachment {
                            Attachment::Attach(session) => client.sessions.insert(session),
                            Attachment::Detach(session) => client.sessions.remove(&session),
                        };
                    }
                    let _ = pending.reply.send(result.map(|value| Reply { seq, value }));
                }
                true
            }
            Ok(Incoming::Event { seq, payload }) => match self.sequence.next(seq, payload) {
                Next::Forward(event) => {
                    client.follow(&event);
                    outbox.send(Update::Event { seq, event })
                }
                Next::Skip => true,
                Next::Refresh(_) => false,
            },
            Ok(Incoming::Unknown) => true,
            Ok(Incoming::Welcome(_)) | Err(_) => false,
        }
    }

    /// Sends a call and returns whether the connection is still usable.
    async fn send_call(
        &mut self,
        method: String,
        payload: Value,
        attachment: Option<Attachment>,
        reply: oneshot::Sender<Result<Reply<Value>>>,
    ) -> bool {
        self.next_id += 1;
        let id = self.next_id.to_string();
        let text = match wire::request(&id, &method, &payload, self.limit) {
            Ok(text) => text,
            Err(error) => {
                let _ = reply.send(Err(error));
                return true;
            }
        };
        if self.socket.send(Message::text(text)).await.is_err() {
            let _ = reply.send(Err(Error::ControlLost));
            return false;
        }
        self.pending.insert(
            id,
            Pending {
                method,
                attachment,
                reply,
            },
        );
        true
    }

    fn fail_pending(&mut self) {
        for (_, pending) in self.pending.drain() {
            let _ = pending.reply.send(Err(Error::ControlLost));
        }
    }
}
