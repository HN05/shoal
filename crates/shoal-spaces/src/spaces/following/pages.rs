//! Reading a session file's events by page, and what tells the file a page
//! was read from. The daemon keeps no page: it reads one from the file each
//! time it is asked for.
use std::{
    fs::{File, Metadata},
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use agent_sessions::{PAGE, Page};
use anyhow::{Context as _, Result};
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

/// What tells the file `metadata` describes apart from one written anew at
/// its path.
pub fn identity(metadata: &Metadata) -> FileIdentity {
    let created = metadata.created().ok();
    let created = created.and_then(|created| created.duration_since(UNIX_EPOCH).ok());
    FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
        created: created.and_then(|created| u64::try_from(created.as_nanos()).ok()),
    }
}

/// `path` opened, with its length, refused when it is no longer the file
/// `expected` names, as one its tool wrote anew.
pub fn open_as(path: &Path, expected: Option<&FileIdentity>) -> Result<(File, u64)> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if expected.is_some_and(|expected| *expected != identity(&metadata)) {
        let message = format!("{} was written anew since it was read", path.display());
        return Err(Refusal::new(Reason::NotFound, message).into());
    }
    Ok((file, metadata.len()))
}

/// The events of `page` of `file`, the session file at `path`, that
/// `parser`, which read nothing, makes, newest first.
pub fn read_page(
    path: &Path,
    file: &Path,
    identity: &FileIdentity,
    page: Page,
    parser: agent_sessions::Session,
) -> Result<SessionPage> {
    let (mut opened, size) = open_as(path, Some(identity))?;
    let at = page.read_from();
    let mut bytes = Vec::new();
    // A record past the page's end comes whole, so read on until it ends.
    let mut length = PAGE + (64 << 10);
    let records = loop {
        read_block(&mut opened, at, length, &mut bytes)?;
        let to_end = at + bytes.len() as u64 >= size;
        match page.records(at, &bytes, to_end) {
            Some(records) => break records,
            None if to_end => anyhow::bail!("{} has no page {}", file.display(), page.0),
            None => length *= 2,
        }
    };
    let range = records.at..records.at + records.bytes.len() as u64;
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
