//! Reading the events the daemon parses from a space's agent session's
//! files, by page, and fetching the bodies the events name.
use std::{ops::Range, path::PathBuf};

use agent_sessions::Page;
use anyhow::Result;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    protocol::SpaceMethod,
    space_names::SpaceSelector,
    transcripts::events::{FileIdentity, SessionPage},
};

use crate::{
    connection::{Daemon, request},
    files::FileRead,
};

/// The events of `page` of `file`, a file of `session` of `space`, newest
/// first, wherever the space runs. Refused once the file is no longer the
/// one `identity` names, as when its tool wrote it anew.
pub async fn read_session_page(
    daemon: &impl Daemon,
    space: SpaceSelector,
    session: AgentSessionId,
    (file, identity): (PathBuf, FileIdentity),
    page: Page,
) -> Result<SessionPage> {
    let method = SpaceMethod::ReadSessionPage {
        space,
        session,
        file,
        identity,
        page,
    };
    request(daemon, method).await
}

/// Where a body an event names lies: its range of the event's file, or a
/// file of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyAt {
    pub file: PathBuf,
    /// The file the event came from, for a body in it.
    pub identity: Option<FileIdentity>,
    /// None for all of the file.
    pub range: Option<Range<u64>>,
}

/// The bytes of a body of `session` of `space`, as the space's machine
/// reads them, on a connection of its own, so that it never holds up a
/// follow. Fails at once when the daemon refuses, as for a file its tool
/// wrote anew.
pub async fn read_session_body(
    daemon: &impl Daemon,
    space: SpaceSelector,
    session: AgentSessionId,
    at: BodyAt,
) -> Result<FileRead> {
    let method = SpaceMethod::ReadSessionBody {
        space,
        session,
        file: at.file,
        identity: at.identity,
        range: at.range,
    };
    FileRead::open(daemon, method).await
}
