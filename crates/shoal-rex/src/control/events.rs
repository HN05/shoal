use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::model::SessionSummary;
use crate::{BlockId, ClientId, Error, Result, SessionId, WindowId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    SessionCreated(SessionSummary),
    SessionDestroyed {
        session: SessionId,
    },
    SessionMoved {
        session: SessionId,
        /// The session that now follows the moved one, or none when it is last.
        before: Option<SessionId>,
    },
    Session {
        session: SessionId,
        event: SessionEvent,
    },
    /// An event this client does not interpret, by its name.
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    BlockCreated {
        block: BlockId,
    },
    BlockClosed {
        block: BlockId,
    },
    BlockOwnerChanged {
        block: BlockId,
        owner: Option<ClientId>,
        previous: Option<ClientId>,
        reason: OwnerChange,
    },
    WindowCreated {
        window: WindowId,
        label: String,
    },
    WindowClosed {
        window: WindowId,
    },
    LabelChanged {
        label: String,
    },
    /// The session's view changed. Its revision only grows, but events can arrive out of order.
    ViewChanged {
        revision: u64,
    },
    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerChange {
    Create,
    Take,
    Request,
    Disown,
    Lost,
    Disconnect,
    Restore,
    #[serde(other)]
    Unknown,
}

pub(crate) enum Decoded {
    Event(Event),
    /// The server replaced an event that exceeded the message limit.
    Dropped,
}

#[derive(Deserialize)]
struct Named {
    #[serde(rename = "type")]
    name: String,
    #[serde(default)]
    payload: Value,
}

#[derive(Deserialize)]
struct SessionEnvelope {
    session_id: SessionId,
    event: Named,
}

#[derive(Deserialize)]
struct SessionCreated {
    session: SessionSummary,
}

#[derive(Deserialize)]
struct SessionOnly {
    session_id: SessionId,
}

#[derive(Deserialize)]
struct Moved {
    session_id: SessionId,
    #[serde(default)]
    before_session_id: Option<SessionId>,
}

#[derive(Deserialize)]
struct BlockOnly {
    block_id: BlockId,
}

#[derive(Deserialize)]
struct OwnerChanged {
    block_id: BlockId,
    #[serde(default)]
    owner: Option<ClientId>,
    #[serde(default)]
    previous: Option<ClientId>,
    #[serde(default = "unknown_reason")]
    reason: OwnerChange,
}

fn unknown_reason() -> OwnerChange {
    OwnerChange::Unknown
}

#[derive(Deserialize)]
struct WindowCreated {
    window_id: WindowId,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
struct WindowOnly {
    window_id: WindowId,
}

#[derive(Deserialize)]
struct LabelChanged {
    label: String,
}

#[derive(Deserialize)]
struct ViewChanged {
    revision: u64,
}

pub(crate) fn decode(payload: Value) -> Result<Decoded> {
    let named: Named = fields(payload)?;
    let event = match named.name.as_str() {
        "event_dropped" => return Ok(Decoded::Dropped),
        "session_event" => {
            let envelope: SessionEnvelope = fields(named.payload)?;
            if envelope.event.name == "session_destroyed" {
                return Ok(Decoded::Event(Event::SessionDestroyed {
                    session: envelope.session_id,
                }));
            }
            Event::Session {
                session: envelope.session_id,
                event: session_event(envelope.event)?,
            }
        }
        "session_created" => {
            Event::SessionCreated(fields::<SessionCreated>(named.payload)?.session)
        }
        "session_destroyed" => Event::SessionDestroyed {
            session: fields::<SessionOnly>(named.payload)?.session_id,
        },
        "session_moved" => {
            let moved: Moved = fields(named.payload)?;
            Event::SessionMoved {
                session: moved.session_id,
                before: moved.before_session_id,
            }
        }
        _ => Event::Other(named.name),
    };
    Ok(Decoded::Event(event))
}

fn session_event(named: Named) -> Result<SessionEvent> {
    Ok(match named.name.as_str() {
        "block_created" => SessionEvent::BlockCreated {
            block: fields::<BlockOnly>(named.payload)?.block_id,
        },
        "block_closed" => SessionEvent::BlockClosed {
            block: fields::<BlockOnly>(named.payload)?.block_id,
        },
        "block_owner_changed" => {
            let changed: OwnerChanged = fields(named.payload)?;
            SessionEvent::BlockOwnerChanged {
                block: changed.block_id,
                owner: changed.owner,
                previous: changed.previous,
                reason: changed.reason,
            }
        }
        "window_created" => {
            let created: WindowCreated = fields(named.payload)?;
            SessionEvent::WindowCreated {
                window: created.window_id,
                label: created.label,
            }
        }
        "window_closed" => SessionEvent::WindowClosed {
            window: fields::<WindowOnly>(named.payload)?.window_id,
        },
        "session_label_changed" => SessionEvent::LabelChanged {
            label: fields::<LabelChanged>(named.payload)?.label,
        },
        "session_view_changed" => SessionEvent::ViewChanged {
            revision: fields::<ViewChanged>(named.payload)?.revision,
        },
        _ => SessionEvent::Other(named.name),
    })
}

fn fields<T: DeserializeOwned>(payload: Value) -> Result<T> {
    serde_json::from_value(payload)
        .map_err(|error| Error::protocol(format!("invalid event: {error}")))
}
