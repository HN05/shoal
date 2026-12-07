//! An attached file's bytes streamed to a caller, as to one on another
//! machine.
use crate::Spaces;

use anyhow::{Context as _, Result};
use shoal_protocol::{files::AttachedFile, space_names::SpaceSelector};
use std::fs::File;
use tokio::net::UnixStream;

use crate::{byte_streams::stream_bytes, frames::OperationGuard};

pub struct OpenedCopy(File);

impl Spaces {
    /// Also opens a file kept for a removed space of that ID.
    pub async fn open_attached_file(
        &self,
        selector: &SpaceSelector,
        id: i64,
    ) -> Result<OpenedCopy> {
        let file = self.attached_file(selector, id).await?;
        // Every record of this machine's store names its copy here.
        let path = file
            .path()
            .context("the attached file's copy is elsewhere")?;
        let copy = File::open(path).with_context(|| format!("read {}", path.display()))?;
        Ok(OpenedCopy(copy))
    }

    /// Also finds a file kept for a removed space of that ID.
    pub async fn attached_file(&self, selector: &SpaceSelector, id: i64) -> Result<AttachedFile> {
        let files = self.attached_files(selector).await?;
        (files.into_iter().find(|file| file.id == id))
            .with_context(|| format!("space {selector} has no attached file {id}"))
    }

    /// Sends the end last. Stops when the client hangs up or a daemon restart
    /// closes the answer.
    pub async fn stream_attached_file(
        &self,
        stream: UnixStream,
        id: u64,
        OpenedCopy(copy): OpenedCopy,
        startup: OperationGuard,
    ) -> Result<()> {
        stream_bytes(&self.gates, stream, id, copy, startup).await
    }
}
