//! Reading a session file's events by page, and what tells the file a page
//! was read from. The daemon keeps no page: it reads one from the file each
//! time it is asked for.
use std::{
    fs::File,
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use agent_sessions::{PAGE, Page};
use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    space_names::SpaceSelector,
    transcripts::events::{FileIdentity, SessionPage},
};

use super::{file_path, reading::read_block};
use crate::{
    Spaces,
    daemon::Daemon,
    refusal::{Reason, Refusal},
};

impl Spaces {
    /// The events of `page` of `file`, a file of `session` of the space,
    /// newest first, while it is the file `identity` names.
    pub async fn read_session_page(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: AgentSessionId,
        (file, identity): (PathBuf, FileIdentity),
        page: Page,
    ) -> Result<SessionPage> {
        let source = self.session_source(daemon, selector, Some(session)).await?;
        let path = file_path(&source, &file).await?;
        let parser = source.session.parser();
        let parser = parser.context("Shoal does not parse the files of this session's tool")?;
        let reading =
            tokio::task::spawn_blocking(move || read_page(&path, &file, &identity, page, parser));
        reading.await.context("read a session file")?
    }
}

/// The most of a file's first line whose digest its identity holds. A tool
/// writes a record whole, and its first names the session and when it
/// started, so a file that only grows keeps the digest.
const HEAD: u64 = 4 << 10;

/// What tells `file` apart from one written anew at its path.
pub fn identity(file: &mut File) -> std::io::Result<FileIdentity> {
    let metadata = file.metadata()?;
    let mut head = Vec::new();
    read_block(file, 0, HEAD, &mut head)?;
    let first_line = head.iter().position(|&byte| byte == b'\n');
    let digest = Sha256::digest(&head[..first_line.map_or(head.len(), |end| end + 1)]);
    let created = metadata.created().ok();
    let created = created.and_then(|created| created.duration_since(UNIX_EPOCH).ok());
    Ok(FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
        created: created.and_then(|created| u64::try_from(created.as_nanos()).ok()),
        head: u64::from_be_bytes(digest[..8].try_into().unwrap_or_default()),
    })
}

/// `path` opened, with its length, refused when it is no longer the file
/// `expected` names, as one its tool wrote anew.
pub fn open_as(path: &Path, expected: Option<&FileIdentity>) -> Result<(File, u64)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if let Some(expected) = expected
        && *expected != identity(&mut file)?
    {
        let message = format!("{} was written anew since it was read", path.display());
        return Err(Refusal::new(Reason::NotFound, message).into());
    }
    Ok((file, size))
}

/// The events of `page` of `file`, the session file at `path`, that
/// `parser`, which read nothing, makes, newest first, once it read the page
/// before for what that leaves.
pub fn read_page(
    path: &Path,
    file: &Path,
    identity: &FileIdentity,
    page: Page,
    mut parser: agent_sessions::Session,
) -> Result<SessionPage> {
    let (mut opened, size) = open_as(path, Some(identity))?;
    let at = page.before().unwrap_or(page).read_from();
    let mut bytes = Vec::new();
    // A record past the page's end comes whole, so read on until it ends.
    let mut length = PAGE + (64 << 10);
    let records = loop {
        read_block(&mut opened, at, length, &mut bytes)?;
        let to_end = at + bytes.len() as u64 >= size;
        match parser.page_records(file, page, (at, &bytes), to_end) {
            Some(records) => break records,
            None if to_end => anyhow::bail!("{} has no page {}", file.display(), page.0),
            None => length *= 2,
        }
    };
    let range = records.at..records.at + records.bytes.len() as u64;
    let before = page.before();
    let before = before.and_then(|before| parser.page_records(file, before, (at, &bytes), true));
    if let Some(before) = before {
        parser.prime(file, before);
    }
    Ok(SessionPage {
        file: file.to_owned(),
        identity: identity.clone(),
        page,
        records: range,
        events: parser.page(file, records),
    })
}

#[cfg(test)]
mod tests;
