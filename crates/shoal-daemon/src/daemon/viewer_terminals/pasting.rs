use std::{path::Path, sync::Arc};

use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{files::AttachedFile, space_names::SpaceSelector};

use crate::daemon::Manager;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

pub(super) const NOT_TYPED: &str = "\r\nshoal: the pasted file was not typed: ";

const PLAIN: &[u8] = b"/._-+,:@%=";

pub(super) struct Pastes(Option<(Arc<Manager>, SpaceId)>);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pasted {
    Typed(Vec<u8>),
    Notice(Vec<u8>),
}

impl Pastes {
    pub(super) fn from_space(manager: Arc<Manager>, space: SpaceId) -> Self {
        Self(Some((manager, space)))
    }

    pub(super) fn none() -> Self {
        Self(None)
    }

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

/// As terminals paste a dropped file's path, which agents read as one path.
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
