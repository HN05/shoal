//! A body a session's event names, streamed from its file on a request of
//! its own, so that a large one never holds up a follow.
use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom, Take},
    ops::Range,
    path::PathBuf,
};

use anyhow::{Context as _, Result};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{space_names::SpaceSelector, transcripts::events::FileIdentity};
use tokio::net::UnixStream;

use super::{file_path, pages::open_as};
use crate::{Spaces, byte_streams::stream_bytes, daemon::Daemon, frames::OperationGuard};

/// A session file opened at a body's start, which reads to its end.
pub struct OpenedBody(Take<File>);

/// Where a body lies in a session's file: the whole file without a range.
pub struct BodyAt {
    pub file: PathBuf,
    pub identity: Option<FileIdentity>,
    pub range: Option<Range<u64>>,
}

impl Spaces {
    /// The body `at` names in a file of `session` of the space, refused
    /// once the file is no longer the one its identity names.
    pub async fn open_session_body(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        session: AgentSessionId,
        at: BodyAt,
    ) -> Result<OpenedBody> {
        let source = self.session_source(daemon, selector, Some(session)).await?;
        let path = file_path(&source, &at.file).await?;
        let opening = tokio::task::spawn_blocking(move || {
            let (mut file, size) = open_as(&path, at.identity.as_ref())?;
            let range = at.range.unwrap_or(0..size);
            file.seek(SeekFrom::Start(range.start))?;
            Ok(OpenedBody(file.take(range.end.saturating_sub(range.start))))
        });
        opening.await.context("open a session file")?
    }

    /// Sends the body's bytes, then their end, as [`Self::stream_attached_file`]
    /// does.
    pub async fn stream_session_body(
        &self,
        stream: UnixStream,
        id: u64,
        OpenedBody(body): OpenedBody,
        startup: OperationGuard,
    ) -> Result<()> {
        stream_bytes(&self.gates, stream, id, body, startup).await
    }
}
