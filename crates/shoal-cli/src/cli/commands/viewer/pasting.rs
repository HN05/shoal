//! Pasting an image into a session on another machine, which cannot read
//! this machine's clipboard or files: the viewer attaches the image to the
//! viewed space, then has that machine type the attached copy's path.
use std::{collections::VecDeque, path::Path};

use anyhow::Context as _;
use futures_util::future::LocalBoxFuture;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    attaching::ToSession,
    files::{MAX_FILE_BYTES, UploadSource},
    space_names::SpaceSelector,
};

use super::terminal;
use crate::{
    cli::context::Context,
    client::{
        files::{Upload, upload},
        following::Followed,
    },
    time::UnixTime,
};

mod clipboard;
mod reads;

use clipboard::{Image, ImageClipboard};
use reads::Read;

/// Where the viewer's pasted images go.
pub(super) struct Paster {
    /// The viewed space, which keeps them; none for a demo, which takes
    /// no images.
    space: Option<SpaceId>,
    clipboard: Option<Box<dyn ImageClipboard>>,
}

/// The reads from the terminal on their way to the session, in order: each
/// waits while the paste before it is attached, which holds up neither the
/// screen nor sizes.
pub(super) struct Typing<'a> {
    ctx: &'a Context,
    paster: &'a Paster,
    /// The frame of the read at the front, kept across polls, so that a
    /// paste goes on while other events are handled.
    sending: Option<LocalBoxFuture<'a, Option<ToSession>>>,
    held: VecDeque<Vec<u8>>,
}

impl<'a> Typing<'a> {
    pub(super) fn new(ctx: &'a Context, paster: &'a Paster) -> Self {
        Self {
            ctx,
            paster,
            sending: None,
            held: VecDeque::new(),
        }
    }

    pub(super) fn typed(&mut self, keys: Vec<u8>) {
        self.held.push_back(keys);
    }

    /// Whether a read waits to be sent.
    pub(super) fn waits(&self) -> bool {
        self.sending.is_some() || !self.held.is_empty()
    }

    /// The frame of the next read, once it is ready; none for a paste that
    /// sends nothing. Cancelling it loses nothing.
    pub(super) async fn next(&mut self) -> Option<ToSession> {
        let (ctx, paster) = (self.ctx, self.paster);
        let sending = match &mut self.sending {
            Some(sending) => sending,
            sending @ None => {
                let keys = self.held.pop_front()?;
                sending.insert(Box::pin(paster.frame(ctx, keys)))
            }
        };
        let frame = sending.await;
        self.sending = None;
        frame
    }
}

/// An image the user pasted, under the name it is attached as.
struct Pasted {
    name: String,
    bytes: Bytes,
}

enum Bytes {
    Read(Vec<u8>),
    /// A file above the limit, left unread.
    AboveLimit,
}

impl Paster {
    pub(super) fn new(ctx: &Context, followed: &Followed) -> Self {
        let space = match followed {
            Followed::Session { space, .. } => Some(space.clone()),
            Followed::Demo { .. } => None,
        };
        Self {
            space,
            clipboard: clipboard::of_this_machine(&ctx.env),
        }
    }

    /// The frame that carries `keys`, a read from the terminal, to the
    /// session: the keys themselves, or the paste of the image they paste
    /// once it is attached. None for an image it could not attach, which
    /// it tells the user of.
    pub(super) async fn frame(&self, ctx: &Context, keys: Vec<u8>) -> Option<ToSession> {
        let Some(space) = &self.space else {
            return Some(ToSession::Keys(keys));
        };
        let pasted = match reads::classify(&keys, Path::is_file) {
            Read::Keys => None,
            Read::ClipboardPaste => self.clipboard_image().await,
            Read::FilePaste(path) => dropped_file(&path),
        };
        match pasted {
            Some(pasted) => attach(ctx, space, pasted).await,
            None => Some(ToSession::Keys(keys)),
        }
    }

    async fn clipboard_image(&self) -> Option<Pasted> {
        let Image { bytes, extension } = self.clipboard.as_ref()?.image().await?;
        let name = format!("pasted-{}.{extension}", UnixTime::now().seconds());
        let bytes = Bytes::Read(bytes);
        Some(Pasted { name, bytes })
    }
}

/// The dropped file at `path`; none when it cannot be read, so its path
/// goes on as typed. A file above the limit is not read: its paste is
/// refused by its size alone.
fn dropped_file(path: &Path) -> Option<Pasted> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return Some(Pasted {
            name,
            bytes: Bytes::AboveLimit,
        });
    }
    let bytes = Bytes::Read(std::fs::read(path).ok()?);
    Some(Pasted { name, bytes })
}

/// The paste of `pasted` once it is attached to `space`; none when it is
/// too large or attaching fails, which the user is told.
async fn attach(ctx: &Context, space: &SpaceId, pasted: Pasted) -> Option<ToSession> {
    let Pasted { name, bytes } = pasted;
    let bytes = match bytes {
        Bytes::Read(bytes) if bytes.len() as u64 <= MAX_FILE_BYTES => bytes,
        Bytes::Read(_) | Bytes::AboveLimit => {
            let limit = MAX_FILE_BYTES / 1024 / 1024;
            terminal::notice(&format!("{name} is above {limit} MiB and was not pasted"));
            return None;
        }
    };
    let pasted = Upload {
        space: SpaceSelector::id(space),
        name: name.clone(),
        title: None,
        source: UploadSource::Pasted,
    };
    let attached = upload(&ctx.paths, pasted, &bytes).await;
    match attached.and_then(|files| files.first().map(|file| file.id).context("no record came")) {
        Ok(id) => Some(ToSession::PasteFile(id)),
        Err(error) => {
            terminal::notice(&format!("{name} was not pasted: {error:#}"));
            None
        }
    }
}
