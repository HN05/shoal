use std::{io::Write, path::PathBuf};

use anyhow::Result;
use shoal_protocol::files::{AttachedFile, FetchedDirectory, NewFile, UploadSource};
use shoal_protocol::protocol::{Body, FileMethod, Method, Responses};
use shoal_protocol::space_names::SpaceSelector;
use tokio::io::{AsyncWriteExt as _, BufReader};

use crate::connection::Stream;

use crate::connection::{Daemon, PreparedPages, open_buffered, request};

pub fn list(space: SpaceSelector) -> PreparedPages<AttachedFile> {
    PreparedPages::new(FileMethod::ListFiles { space })
}

/// The record of the file `id`, which a caller that may read the file
/// gets without listing the rest of `space`'s files.
pub fn record(space: SpaceSelector, id: i64) -> PreparedPages<AttachedFile> {
    PreparedPages::new(FileMethod::FileRecord { space, id })
}

pub fn add(space: SpaceSelector, files: Vec<NewFile>) -> PreparedPages<AttachedFile> {
    PreparedPages::new(FileMethod::AddFiles { space, files })
}

/// The records of the files of `space` that `names` and `ids` select, or
/// all of them. Files chosen only by record come one by one, so a caller
/// that may read them, such as a thread's reader for its posted files,
/// needs no listing of the space.
pub async fn selected(
    daemon: &impl Daemon,
    space: SpaceSelector,
    names: &[String],
    ids: &[i64],
) -> Result<Vec<AttachedFile>> {
    if names.is_empty() && !ids.is_empty() {
        let mut files = Vec::with_capacity(ids.len());
        for &id in ids {
            files.extend(record(space.clone(), id).send(daemon).await?);
        }
        return Ok(files);
    }
    let files = list(space).send(daemon).await?;
    let selected = shoal_protocol::files::selected(&files, names, ids)?;
    Ok(selected.into_iter().cloned().collect())
}

/// Attach to `to` copies of the files of `space` that `names` and `ids`
/// select, or all of them.
pub fn add_from(
    space: SpaceSelector,
    to: SpaceSelector,
    names: Vec<String>,
    ids: Vec<i64>,
) -> PreparedPages<AttachedFile> {
    PreparedPages::new(FileMethod::AddFilesFrom {
        space,
        to,
        names,
        ids,
    })
}

/// A file the caller sends, which the space's machine attaches to `space`
/// as `name`.
pub struct Upload {
    pub space: SpaceSelector,
    pub name: String,
    pub title: Option<String>,
    pub source: UploadSource,
}

/// Send `contents` to the machine of the upload's space, which attaches
/// them; the file's record once it is attached. Fails before sending as
/// the daemon refuses, as for a space outside the caller's reach.
pub async fn upload(
    daemon: &impl Daemon,
    upload: Upload,
    contents: &[u8],
) -> Result<Vec<AttachedFile>> {
    let method = FileMethod::UploadFile {
        space: upload.space,
        name: upload.name,
        bytes: contents.len() as u64,
        title: upload.title,
        source: upload.source,
    };
    let (mut stream, first) = open_buffered(daemon, method).await?;
    match first.into_result()? {
        Body::Ok => {}
        body => return Err(body.unexpected("Ok")),
    }
    stream.get_mut().write_all(contents).await?;
    stream.get_mut().shutdown().await?;
    let mut responses = Responses::new(stream);
    loop {
        match responses.next().await?.body.into_result()? {
            Body::AttachedFiles(files) => return Ok(files),
            Body::Keepalive => {}
            body => return Err(body.unexpected("AttachedFiles")),
        }
    }
}

/// Delete the files of `space`, or of every space the caller reaches, that
/// `names` and `ids` select.
pub fn remove(
    space: Option<SpaceSelector>,
    names: Vec<String>,
    ids: Vec<i64>,
) -> PreparedPages<AttachedFile> {
    PreparedPages::new(FileMethod::RemoveFiles { space, names, ids })
}

/// The directory, marked as Shoal's, where the caller's machine keeps the
/// copies it fetches of `space`'s files from the machine that keeps them.
pub async fn fetched_directory(daemon: &impl Daemon, space: SpaceSelector) -> Result<PathBuf> {
    let method = FileMethod::FetchedDirectory { space };
    let directory: FetchedDirectory = request(daemon, method).await?;
    Ok(directory.path)
}

pub struct FileRead {
    responses: Responses<BufReader<Stream>>,
    first: Option<Body>,
}

/// Fails at once when the daemon refuses, as for a file outside the
/// caller's scope or one kept on a machine that is offline.
pub async fn read(daemon: &impl Daemon, space: SpaceSelector, id: i64) -> Result<FileRead> {
    FileRead::open(daemon, FileMethod::ReadFile { space, id }).await
}

impl FileRead {
    pub(crate) async fn open(daemon: &impl Daemon, method: impl Into<Method>) -> Result<Self> {
        let (stream, first) = open_buffered(daemon, method).await?;
        Ok(Self {
            responses: Responses::new(stream),
            first: Some(first.into_result()?),
        })
    }

    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let body = match self.first.take() {
            Some(body) => body,
            None => self.responses.next().await?.body.into_result()?,
        };
        match body {
            Body::FileBytes(bytes) => bytes.bytes(),
            body => Err(body.unexpected("FileBytes")),
        }
    }

    /// Write every byte the read brings to `out`.
    pub async fn write_to(mut self, out: &mut impl Write) -> Result<()> {
        while let Some(bytes) = self.next().await? {
            out.write_all(&bytes)?;
        }
        Ok(())
    }

    pub async fn to_end(mut self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(bytes) = self.next().await? {
            all.extend(bytes);
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests;
