mod connection;
mod events;
mod model;
mod sequence;
#[cfg(test)]
mod tests;
mod wire;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

pub use events::{Event, OwnerChange, SessionEvent};
pub use model::{
    AttachedSession, Block, BlockTicket, Claim, Layer, Origin, SessionSummary, SessionView,
    Snapshot, TerminalSize, Window,
};

use crate::{BlockRef, ClientId, Error, Result, SessionId, data::Ticket};
use connection::{Attachment, Command, Settings, Status};

/// What the client tells the server about itself, for showing to people.
#[derive(Clone, Debug, Serialize)]
pub struct ClientInfo {
    pub kind: ClientKind,
    pub name: String,
    pub version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    App,
    Cli,
    Agent,
    Other,
}

/// Which server events a control connection receives besides those of its attached sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventScope {
    /// Session lifecycle and every session's events except block events.
    Session,
    /// Also block events and client events from every session.
    All,
}

/// What the client follows. It renews the subscription after each reconnect.
#[derive(Clone, Debug)]
pub struct Subscription {
    pub scope: EventScope,
    pub sessions: Vec<SessionId>,
    /// Ask for a terminal stream ticket for each block of the attached sessions.
    pub terminal_tickets: bool,
}

/// A method's result with the `seq` of the last event the server had queued before it ran.
/// Events with a higher `seq` happened after the result, so apply them on top of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply<T> {
    pub seq: u64,
    pub value: T,
}

#[derive(Debug)]
pub enum Update {
    /// State that replaces everything the caller knew before.
    Snapshot(Snapshot),
    Event {
        seq: u64,
        event: Event,
    },
    /// The client gave up and makes no more calls.
    Closed(Error),
}

/// A control connection to one Rex server that reconnects on its own. Clones share it, and it
/// closes once every clone and every block stream that uses it is gone.
#[derive(Clone)]
pub struct Control {
    shared: Arc<Shared>,
}

struct Shared {
    socket: PathBuf,
    commands: mpsc::UnboundedSender<Command>,
    status: watch::Receiver<Status>,
}

/// The snapshots and events of a control connection, in order.
pub struct Updates {
    receiver: mpsc::UnboundedReceiver<Update>,
    queued: Arc<AtomicUsize>,
}

impl Updates {
    pub async fn next(&mut self) -> Option<Update> {
        let update = self.receiver.recv().await?;
        self.queued.fetch_sub(1, Ordering::Relaxed);
        Some(update)
    }
}

#[derive(Deserialize)]
struct Attached {
    view: SessionView,
}

#[derive(Deserialize)]
struct Owners {
    blocks: Vec<model::Block>,
}

#[derive(Deserialize)]
struct Granted {
    ticket: String,
}

impl Control {
    /// Connects to the server's Unix socket and subscribes. The first update is the snapshot.
    pub async fn connect(
        socket: &Path,
        client: ClientInfo,
        subscription: Subscription,
    ) -> Result<(Self, Updates)> {
        let settings = Settings {
            socket: socket.to_owned(),
            client,
            scope: subscription.scope,
            terminal_tickets: subscription.terminal_tickets,
        };
        let sessions = subscription.sessions.into_iter().collect();
        let established = connection::establish(&settings, &sessions, None).await?;
        let (outbox, receiver, queued) = connection::outbox();
        let (client, connection) = connection::Client::start(settings, established, &outbox)?;
        let (status_sender, status) = watch::channel(Status::Connected(client.identity().clone()));
        let (commands, command_receiver) = mpsc::unbounded_channel();
        tokio::spawn(connection::run(
            client,
            connection,
            command_receiver,
            outbox,
            status_sender,
        ));
        let control = Self {
            shared: Arc::new(Shared {
                socket: socket.to_owned(),
                commands,
                status,
            }),
        };
        Ok((control, Updates { receiver, queued }))
    }

    /// Calls any method. A call that fails with [`Error::ControlLost`] may still have run.
    pub async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        payload: impl Serialize,
    ) -> Result<Reply<T>> {
        self.request(method, payload, None).await
    }

    /// Attaches to a session, which the client keeps across reconnects.
    pub async fn attach(&self, session: &SessionId) -> Result<Reply<SessionView>> {
        let payload = json!({ "session_id": session });
        let attachment = Some(Attachment::Attach(session.clone()));
        let reply: Reply<Attached> = self.request("session.attach", payload, attachment).await?;
        Ok(Reply {
            seq: reply.seq,
            value: reply.value.view,
        })
    }

    pub async fn detach(&self, session: &SessionId) -> Result<()> {
        let payload = json!({ "session_id": session });
        let attachment = Some(Attachment::Detach(session.clone()));
        self.request::<Value>("session.detach", payload, attachment)
            .await?;
        Ok(())
    }

    pub async fn view(&self, session: &SessionId) -> Result<Reply<SessionView>> {
        self.call("session.view", json!({ "session_id": session }))
            .await
    }

    /// Claims a block, so the terminal follows this client's size requests. Returns the owner.
    pub async fn own_block(&self, block: &BlockRef, claim: Claim) -> Result<Option<ClientId>> {
        let payload = json!({
            "session_id": block.session,
            "block_ids": [block.block],
            "mode": claim,
        });
        let reply: Reply<Owners> = self.call("session.own_block", payload).await?;
        Ok(owner_of(reply.value, block))
    }

    pub async fn disown_block(&self, block: &BlockRef) -> Result<Option<ClientId>> {
        let payload = json!({ "session_id": block.session, "block_ids": [block.block] });
        let reply: Reply<Owners> = self.call("session.disown_block", payload).await?;
        Ok(owner_of(reply.value, block))
    }

    /// Types text into a terminal. The client never repeats it, even after a reconnect.
    pub async fn write(&self, block: &BlockRef, text: &str) -> Result<()> {
        self.terminal_method::<Value>(block, "write", json!({ "data": text }))
            .await?;
        Ok(())
    }

    /// Requests a terminal size, which applies while this client owns the block or no client
    /// does.
    pub async fn resize(&self, block: &BlockRef, columns: u16, rows: u16) -> Result<()> {
        let size = json!({ "columns": columns, "rows": rows });
        self.terminal_method::<Value>(block, "resize", size).await?;
        Ok(())
    }

    pub async fn terminal_size(&self, block: &BlockRef) -> Result<TerminalSize> {
        self.terminal_method(block, "size", json!({})).await
    }

    /// Gets a single-use ticket for a block's terminal stream. The block's session must be
    /// attached.
    pub async fn data_connect(&self, block: &BlockRef) -> Result<Ticket> {
        let payload = json!({
            "session_id": block.session,
            "block_id": block.block,
            "data_ref_id": crate::data::TERMINAL,
            "subprotocol": crate::data::SUBPROTOCOL,
        });
        let reply: Reply<Granted> = self.call("data.connect", payload).await?;
        Ticket::parse(&reply.value.ticket)
    }

    /// The client's ID while connected. It changes when the server replaces the client.
    pub fn client(&self) -> Option<ClientId> {
        match &*self.shared.status.borrow() {
            Status::Connected(identity) => Some(identity.client.clone()),
            Status::Reconnecting | Status::Closed => None,
        }
    }

    /// Drops the connection without a close frame, as a lost network would.
    #[cfg(feature = "test-support")]
    pub fn drop_connection(&self) {
        let _ = self.shared.commands.send(Command::DropConnection);
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.shared.socket
    }

    /// The ID of the server process, once the client is connected and has a fresh snapshot.
    pub(crate) async fn server_instance(&self, wait: Duration) -> Result<String> {
        let mut status = self.shared.status.clone();
        let settled = status.wait_for(|status| !matches!(status, Status::Reconnecting));
        match tokio::time::timeout(wait, settled).await {
            Err(_) => Err(Error::ControlLost),
            Ok(Err(_)) => Err(Error::ControlClosed),
            Ok(Ok(status)) => match &*status {
                Status::Connected(identity) => Ok(identity.instance.clone()),
                Status::Reconnecting | Status::Closed => Err(Error::ControlClosed),
            },
        }
    }

    async fn terminal_method<T: DeserializeOwned>(
        &self,
        block: &BlockRef,
        method: &str,
        args: Value,
    ) -> Result<T> {
        let payload = json!({ "session_id": block.session, "block_id": block.block, "args": args });
        let method = format!("com.superlogical.terminal.{method}");
        Ok(self.call(&method, payload).await?.value)
    }

    async fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        payload: impl Serialize,
        attachment: Option<Attachment>,
    ) -> Result<Reply<T>> {
        let payload = serde_json::to_value(payload).map_err(Error::protocol)?;
        let (reply, answer) = oneshot::channel();
        let command = Command::Call {
            method: method.to_owned(),
            payload,
            attachment,
            reply,
        };
        self.shared
            .commands
            .send(command)
            .map_err(|_| Error::ControlClosed)?;
        let reply = answer.await.map_err(|_| Error::ControlClosed)??;
        let value = serde_json::from_value(reply.value)
            .map_err(|error| Error::protocol(format!("invalid {method} result: {error}")))?;
        Ok(Reply {
            seq: reply.seq,
            value,
        })
    }
}

fn owner_of(owners: Owners, block: &BlockRef) -> Option<ClientId> {
    owners
        .blocks
        .into_iter()
        .find(|owned| owned.id.as_ref() == Some(&block.block))
        .and_then(|owned| owned.owner)
}
