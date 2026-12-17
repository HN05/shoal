use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    BlockId, BlockRef, ClientId, Error, Result, SessionId, WindowId,
    data::{self, Ticket},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SessionSummary {
    #[serde(rename = "session_id")]
    pub id: SessionId,
    pub label: String,
}

/// A session's windows and the blocks placed in them. A larger revision is a newer view, even
/// across a server restart.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SessionView {
    pub revision: u64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub active_window_id: Option<WindowId>,
    #[serde(default, deserialize_with = "nullable")]
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Window {
    #[serde(rename = "window_id")]
    pub id: Option<WindowId>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub focused_block_id: Option<BlockId>,
    #[serde(default, deserialize_with = "nullable")]
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Layer {
    #[serde(default, deserialize_with = "nullable")]
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Block {
    #[serde(rename = "block_id")]
    pub id: Option<BlockId>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub owner: Option<ClientId>,
}

impl SessionView {
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.windows
            .iter()
            .flat_map(|window| &window.layers)
            .flat_map(|layer| &layer.blocks)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TerminalSize {
    pub columns: u16,
    pub rows: u16,
    /// The client whose requested size the terminal uses.
    #[serde(default)]
    pub owner: Option<ClientId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Claim {
    /// Become the owner now.
    Take,
    /// Become the owner once the current owner gives the block up.
    Request,
}

/// The state that replaces whatever the client knew before. Events with a higher `seq` follow.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub origin: Origin,
    pub client: ClientId,
    pub sessions: Vec<SessionSummary>,
    pub attached: Vec<AttachedSession>,
    pub terminal_tickets: Vec<BlockTicket>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Connected,
    /// The connection dropped or fell behind, and the same client continues on the same server.
    Refreshed,
    /// The server no longer knew the client, so its ownership and block streams ended.
    ClientReplaced,
    /// A new server process answered. Blocks may have ended with the previous one.
    ServerRestarted,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AttachedSession {
    pub session: SessionSummary,
    pub view: SessionView,
}

#[derive(Clone, Debug)]
pub struct BlockTicket {
    pub block: BlockRef,
    pub ticket: Ticket,
    pub expires_in: Duration,
}

/// The server process and client that a control connection reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub instance: String,
    pub client: ClientId,
}

pub(crate) fn origin(previous: Option<&Identity>, resumed: bool, instance: &str) -> Origin {
    match previous {
        None => Origin::Connected,
        Some(previous) if previous.instance != instance => Origin::ServerRestarted,
        Some(_) if !resumed => Origin::ClientReplaced,
        Some(_) => Origin::Refreshed,
    }
}

#[derive(Serialize)]
pub(crate) struct BootstrapRequest<'a> {
    pub event_scope: super::EventScope,
    pub attach_session_ids: &'a [SessionId],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_tickets: Option<&'a [TicketRequest]>,
}

#[derive(Serialize)]
pub(crate) struct TicketRequest {
    creator_name: &'static str,
    data_ref_id: &'static str,
    subprotocol: &'static str,
}

pub(crate) const TERMINAL_TICKETS: TicketRequest = TicketRequest {
    creator_name: "com.superlogical.terminal",
    data_ref_id: data::TERMINAL,
    subprotocol: data::SUBPROTOCOL,
};

#[derive(Deserialize)]
pub(crate) struct BootstrapResult {
    pub client_id: ClientId,
    pub server_status: ServerStatus,
    pub attach_all: AttachAll,
    #[serde(default, deserialize_with = "nullable")]
    pub attached_sessions: Vec<AttachedSession>,
    #[serde(default, deserialize_with = "nullable")]
    pub data_tickets: Vec<WireTicket>,
}

#[derive(Deserialize)]
pub(crate) struct ServerStatus {
    pub instance_id: String,
}

#[derive(Deserialize)]
pub(crate) struct AttachAll {
    #[serde(default, deserialize_with = "nullable")]
    pub sessions: Vec<SessionSummary>,
}

#[derive(Deserialize)]
pub(crate) struct WireTicket {
    session_id: SessionId,
    block_id: BlockId,
    ticket: String,
    expires_in_ms: u64,
}

impl WireTicket {
    pub(crate) fn parse(self) -> Result<BlockTicket> {
        Ok(BlockTicket {
            block: BlockRef {
                session: self.session_id,
                block: self.block_id,
            },
            ticket: Ticket::parse(&self.ticket)?,
            expires_in: Duration::from_millis(self.expires_in_ms),
        })
    }
}

impl BootstrapResult {
    pub(crate) fn snapshot(self, origin: Origin) -> Result<Snapshot> {
        Ok(Snapshot {
            origin,
            client: self.client_id,
            sessions: self.attach_all.sessions,
            attached: self.attached_sessions,
            terminal_tickets: self
                .data_tickets
                .into_iter()
                .map(WireTicket::parse)
                .collect::<Result<_, Error>>()?,
        })
    }
}

fn nullable<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}
