use std::{borrow::Cow, marker::PhantomData};

use anyhow::{Context as _, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::{
    bytes::{Buf as _, BufMut as _, BytesMut},
    codec::{Decoder, Encoder},
};

use crate::sessions::{HostName, Origin};

pub const MAX_FRAME: usize = 1 << 20;

/// The size of a terminal, in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TerminalSize {
    pub rows: u16,
    pub columns: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Viewer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Box<crate::model::QueueEntry>>,
    #[serde(flatten)]
    pub terminal: Terminal,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Terminal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<TerminalSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<ViewerApp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewerApp {
    pub host: HostName,
    pub label: String,
}

impl Terminal {
    pub fn app(&self, host: HostName) -> Option<&str> {
        let app = self.apps.iter().find(|app| app.host == host);
        app.map(|app| app.label.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenSession {
    pub name: String,
    pub place: Origin,
}

/// What an attach run for a viewer on another machine reports to the
/// daemon that runs it, a line each: the session it chose, or that it shows
/// a conversation, then whether that still runs once the viewer left it, or
/// the machine a move took the space to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttachReport {
    Chosen(ChosenSession),
    /// It shows the conversation of an agent served over ACP, which an
    /// attach after a lost link shows anew.
    Conversation,
    Left {
        open: bool,
    },
    Moved {
        machine: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToSession {
    Keys(Vec<u8>),
    Resize(TerminalSize),
    /// Paste the path of the viewed space's attached file with this record
    /// ID, as a terminal pastes text.
    PasteFile(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromSession {
    Screen(Vec<u8>),
    Session(ChosenSession),
    /// The attach shows the conversation of an agent served over ACP.
    Conversation,
    /// The attach left its session, which still runs when `true`.
    Left(bool),
    /// A move took the space to the joined machine of this name, where
    /// attaching anew finds its agent.
    Moved(String),
    /// The attach ended with this exit code; the last frame.
    Exited(i32),
}

const KEYS: u8 = 1;
const RESIZE: u8 = 2;
const SCREEN: u8 = 3;
const SESSION: u8 = 4;
const EXITED: u8 = 5;
const LEFT: u8 = 6;
const CONVERSATION: u8 = 7;
const PASTE_FILE: u8 = 8;
const MOVED: u8 = 9;

/// The bytes before a frame's own: its tag and its length.
const HEADER: usize = 5;

pub trait AttachFrame: Sized {
    fn parts(&self) -> (u8, Cow<'_, [u8]>);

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
            Self::PasteFile(id) => (PASTE_FILE, Cow::Owned(id.to_be_bytes().to_vec())),
        }
    }

    fn from_parts(tag: u8, bytes: Vec<u8>) -> Result<Self> {
        Ok(match tag {
            KEYS => Self::Keys(bytes),
            RESIZE => Self::Resize(size_of(&bytes)?),
            PASTE_FILE => {
                let id = <[u8; 8]>::try_from(bytes.as_slice()).context("a file's record ID")?;
                Self::PasteFile(i64::from_be_bytes(id))
            }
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
            Self::Conversation => (CONVERSATION, Cow::Borrowed(&[])),
            Self::Left(open) => (LEFT, Cow::Owned(vec![u8::from(*open)])),
            Self::Moved(machine) => (MOVED, Cow::Borrowed(machine.as_bytes())),
            Self::Exited(code) => (EXITED, Cow::Owned(code.to_be_bytes().to_vec())),
        }
    }

    fn from_parts(tag: u8, bytes: Vec<u8>) -> Result<Self> {
        Ok(match tag {
            SCREEN => Self::Screen(bytes),
            SESSION => Self::Session(serde_json::from_slice(&bytes).context("a chosen session")?),
            CONVERSATION => Self::Conversation,
            LEFT => match bytes.as_slice() {
                [open] => Self::Left(*open != 0),
                _ => bail!("a left session's frame holds one byte"),
            },
            MOVED => Self::Moved(String::from_utf8(bytes).context("a machine's name")?),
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
