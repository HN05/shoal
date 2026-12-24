//! Pasting a viewer's attached file into its terminal: the viewer attached
//! the file to the viewed space first, and this machine types its copy's
//! path, as terminals paste a dropped file.
use std::{path::Path, sync::Arc};

use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{files::AttachedFile, space_names::SpaceSelector};

use crate::daemon::Manager;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// How the notice of a file that was not pasted begins.
pub(super) const NOT_TYPED: &str = "\r\nshoal: the pasted file was not typed: ";

/// The punctuation a shell takes as part of a word.
const PLAIN: &[u8] = b"/._-+,:@%=";

/// The attached files a viewer pastes from: those of the viewed space,
/// none for a demo.
pub(super) struct Pastes(Option<(Arc<Manager>, SpaceId)>);

/// What pasting a file does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pasted {
    /// Type these keys into the terminal.
    Typed(Vec<u8>),
    /// Show the viewer this line instead.
    Notice(Vec<u8>),
}

impl Pastes {
    pub(super) fn from_space(manager: Arc<Manager>, space: SpaceId) -> Self {
        Self(Some((manager, space)))
    }

    pub(super) fn none() -> Self {
        Self(None)
    }

    /// Paste the attached file `id` of the viewed space.
    pub(super) async fn paste(&self, id: i64) -> Pasted {
        pasted(self.file(id).await)
    }

    async fn file(&self, id: i64) -> Result<AttachedFile> {
        let Some((manager, space)) = &self.0 else {
            bail!("a demo takes no pasted files");
        };
        let space = SpaceSelector::id(space);
        manager.spaces.attached_file(&space, id).await
    }
}

/// The paste of `file`, as the viewed space's records give it: its copy's
/// path, typed as a terminal pastes text, or why it cannot be.
fn pasted(file: Result<AttachedFile>) -> Pasted {
    let path = file.and_then(|file| {
        let path = file.path().map(Path::to_path_buf);
        path.with_context(|| format!("{} is kept {}, not here", file.name, file.copy.label()))
    });
    match path {
        Ok(path) => {
            let path = escaped(path.as_os_str().as_encoded_bytes());
            Pasted::Typed([PASTE_START, &path, PASTE_END].concat())
        }
        Err(error) => {
            let line = format!("{NOT_TYPED}{error:#}\r\n");
            Pasted::Notice(line.into_bytes())
        }
    }
}

/// `path` with a backslash before each byte a shell would split or expand
/// it at, as terminals paste a dropped file's path, which agents read as one
/// path.
fn escaped(path: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(path.len());
    for &byte in path {
        let plain = !byte.is_ascii() || byte.is_ascii_alphanumeric() || PLAIN.contains(&byte);
        if !plain {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}

#[cfg(test)]
mod tests;
