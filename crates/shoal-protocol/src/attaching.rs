//! The frames that attach a terminal on one machine to an agent's session
//! on another: the screen one way, the viewer's keys and size the other,
//! each as a tag, a length and the bytes.
use std::{borrow::Cow, marker::PhantomData};

use anyhow::{Context as _, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::{
    bytes::{Buf as _, BufMut as _, BytesMut},
    codec::{Decoder, Encoder},
};

use crate::sessions::{HostName, Origin};

/// The most bytes a frame carries.
pub const MAX_FRAME: usize = 1 << 20;

/// The size of a terminal, in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TerminalSize {
    pub rows: u16,
    pub columns: u16,
}

/// The terminal on another machine, or on a device, that an attach shows a
/// session in, and what it asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Viewer {
    /// The session to attach, else the one `shoal attach` chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The place of the session to attach to again after a lost
    /// connection, without waking or restoring the agent a second time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Origin>,
    /// The queue entry whose start the attach follows: it attaches to the
    /// session of that entry's agent once it runs, and fails with the start
    /// as `queue start --attach` does on the entry's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Box<crate::model::QueueEntry>>,
    #[serde(flatten)]
    pub terminal: Terminal,
}

/// The terminal on another machine, or on a device, that shows a place of
/// this one: what Shoal makes the terminal it runs there like, and how the
/// host's apps there reach it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Terminal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<TerminalSize>,
    /// The viewer's `TERM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    /// The viewer's apps that connect to a host's servers on several
    /// machines and show their sessions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<ViewerApp>,
}

/// An app of the viewer's that shows the sessions of a host's servers on
/// several machines, connecting to each as a client of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewerApp {
    pub host: HostName,
    /// The label the app reports to each server.
    pub label: String,
}

impl Terminal {
    /// The label of the viewer's app for `host`, when it has one.
    pub fn app(&self, host: HostName) -> Option<&str> {
        let app = self.apps.iter().find(|app| app.host == host);
        app.map(|app| app.label.as_str())
    }
}

/// The session an attach chose, and where its host keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenSession {
    pub name: String,
    pub place: Origin,
}

/// What an attach run for a viewer on another machine reports to the
/// daemon that runs it, a line each: the session it chose, then whether
/// that session still runs once the viewer left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttachReport {
    Chosen(ChosenSession),
    Left { open: bool },
}

/// What the viewer sends once the owning machine answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToSession {
    /// Keys typed, as the terminal sends them.
    Keys(Vec<u8>),
    /// The viewer's terminal took a new size.
    Resize(TerminalSize),
}

/// What the owning machine sends once it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromSession {
    /// Bytes the attach wrote to its terminal.
    Screen(Vec<u8>),
    /// The session the attach chose, whose place attaching again names.
    Session(ChosenSession),
    /// The attach left its session, which still runs when `true`.
    Left(bool),
    /// The attach ended with this exit code; the last frame.
    Exited(i32),
}

const KEYS: u8 = 1;
const RESIZE: u8 = 2;
const SCREEN: u8 = 3;
const SESSION: u8 = 4;
const EXITED: u8 = 5;
const LEFT: u8 = 6;

/// The bytes before a frame's own: its tag and its length.
const HEADER: usize = 5;

/// A frame that [`AttachCodec`] reads and writes: a tag that says what it
/// is, and its bytes.
pub trait AttachFrame: Sized {
    /// The frame's tag and its bytes.
    fn parts(&self) -> (u8, Cow<'_, [u8]>);

    /// The frame that `tag` and `bytes` make; an error for a tag this side
    /// never reads or bytes that do not fit it.
    fn from_parts(tag: u8, bytes: Vec<u8>) -> Result<Self>;
}

/// Reads and writes one side's frames on a connection, each as its tag, its
/// length as a big-endian `u32` and its bytes. Decoding waits for a whole
/// frame, so a reader that stops keeps a partial one for its next read.
pub struct AttachCodec<F>(PhantomData<fn() -> F>);

impl<F> Default for AttachCodec<F> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<F: AttachFrame> Decoder for AttachCodec<F> {
    type Item = F;
    type Error = anyhow::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<F>> {
        let Some(&[tag, l0, l1, l2, l3]) = src.get(..HEADER) else {
            return Ok(None);
        };
        let length = u32::from_be_bytes([l0, l1, l2, l3]) as usize;
        ensure!(length <= MAX_FRAME, "an attach frame of {length} bytes");
        if src.len() < HEADER + length {
            src.reserve(HEADER + length - src.len());
            return Ok(None);
        }
        src.advance(HEADER);
        let bytes = src.split_to(length);
        F::from_parts(tag, bytes.into()).map(Some)
    }
}

impl<F: AttachFrame> Encoder<F> for AttachCodec<F> {
    type Error = anyhow::Error;

    fn encode(&mut self, frame: F, dst: &mut BytesMut) -> Result<()> {
        let (tag, bytes) = frame.parts();
        ensure!(
            bytes.len() <= MAX_FRAME,
            "an attach frame of {} bytes",
            bytes.len()
        );
        dst.reserve(HEADER + bytes.len());
        dst.put_u8(tag);
        dst.put_u32(bytes.len() as u32);
        dst.extend_from_slice(&bytes);
        Ok(())
    }
}

impl AttachFrame for ToSession {
    fn parts(&self) -> (u8, Cow<'_, [u8]>) {
        match self {
            Self::Keys(keys) => (KEYS, Cow::Borrowed(keys)),
            Self::Resize(size) => (RESIZE, Cow::Owned(size_bytes(*size).to_vec())),
        }
    }

    fn from_parts(tag: u8, bytes: Vec<u8>) -> Result<Self> {
        Ok(match tag {
            KEYS => Self::Keys(bytes),
            RESIZE => Self::Resize(size_of(&bytes)?),
            tag => bail!("unknown attach frame {tag}"),
        })
    }
}

impl AttachFrame for FromSession {
    fn parts(&self) -> (u8, Cow<'_, [u8]>) {
        match self {
            Self::Screen(bytes) => (SCREEN, Cow::Borrowed(bytes)),
            Self::Session(chosen) => (
                SESSION,
                Cow::Owned(serde_json::to_vec(chosen).expect("a session serializes")),
            ),
            Self::Left(open) => (LEFT, Cow::Owned(vec![u8::from(*open)])),
            Self::Exited(code) => (EXITED, Cow::Owned(code.to_be_bytes().to_vec())),
        }
    }

    fn from_parts(tag: u8, bytes: Vec<u8>) -> Result<Self> {
        Ok(match tag {
            SCREEN => Self::Screen(bytes),
            SESSION => Self::Session(serde_json::from_slice(&bytes).context("a chosen session")?),
            LEFT => match bytes.as_slice() {
                [open] => Self::Left(*open != 0),
                _ => bail!("a left session's frame holds one byte"),
            },
            EXITED => {
                let code = <[u8; 4]>::try_from(bytes.as_slice()).context("an exit code")?;
                Self::Exited(i32::from_be_bytes(code))
            }
            tag => bail!("unknown attach frame {tag}"),
        })
    }
}

fn size_bytes(size: TerminalSize) -> [u8; 4] {
    let [r0, r1] = size.rows.to_be_bytes();
    let [c0, c1] = size.columns.to_be_bytes();
    [r0, r1, c0, c1]
}

fn size_of(bytes: &[u8]) -> Result<TerminalSize> {
    let [r0, r1, c0, c1] = <[u8; 4]>::try_from(bytes).context("a terminal size")?;
    Ok(TerminalSize {
        rows: u16::from_be_bytes([r0, r1]),
        columns: u16::from_be_bytes([c0, c1]),
    })
}

#[cfg(test)]
mod tests;
