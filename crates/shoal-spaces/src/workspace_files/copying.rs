//! Adding files to a space on another machine: another space's files, from
//! the machine that keeps them, and files a caller sends, each recorded on
//! the machine of the space that takes it.
use crate::Spaces;
use crate::daemon::Daemon;

use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    files::{FileSource, MAX_FILE_BYTES, UploadSource},
    hub::Member,
    protocol::{self, Body, FileMethod, Operation, Response},
    space_names::SpaceSelector,
};
use std::path::{Path, PathBuf};
use tokio::net::UnixStream;

use super::{AttachedFile, Attacher, NewFile};
use crate::frames::OperationGuard;
use crate::scope::Caller;

/// The files of `space` that `names` and record `ids` select, or all of
/// them when both are empty.
pub struct FilesOf<'a> {
    pub space: &'a SpaceSelector,
    pub names: &'a [String],
    pub ids: &'a [i64],
}

/// The directory in the state directory where this machine keeps the files
/// others send until they are attached.
const RECEIVED: &str = "received";

/// The directory in [`RECEIVED`] where uploaded files wait.
const UPLOADED: &str = "uploaded";

/// A file another machine or a caller sends, which this machine attaches.
pub struct Received {
    pub space: SpaceSelector,
    pub name: String,
    pub bytes: u64,
    pub origin: Origin,
    pub title: Option<String>,
    pub attached_by: Attacher,
}

/// Where a received file comes from, which decides where it waits and the
/// source it lists.
pub enum Origin {
    /// A copy of the file `record` of the space `source`, which the
    /// machine that keeps it sends.
    Copied { source: SpaceId, record: i64 },
    /// A file a caller sends as itself.
    Uploaded(UploadSource),
}

impl Received {
    /// Refuses a file above the limit before any of its bytes are asked for.
    pub fn check_size(&self) -> Result<()> {
        ensure!(
            self.bytes <= MAX_FILE_BYTES,
            "{}: attached files must be at most {} MiB",
            self.name,
            MAX_FILE_BYTES / 1024 / 1024
        );
        Ok(())
    }
}

impl Origin {
    fn source(&self) -> FileSource {
        match self {
            Self::Copied { .. } => FileSource::Added,
            Self::Uploaded(source) => (*source).into(),
        }
    }
}

/// Where a space runs: here, or on the machine that lists it, which knows
/// it by this ID.
enum Running {
    Here,
    Elsewhere(Box<Member>, SpaceSelector),
}

impl Spaces {
    /// Attach to `to` copies of the files `from` selects, as
    /// [`shoal_protocol::files::selected`] reads it. This machine keeps
    /// them; `to` may run on another.
    pub async fn add_files_from(
        &self,
        daemon: &dyn Daemon,
        from: FilesOf<'_>,
        to: &SpaceSelector,
        attacher: &Attacher,
    ) -> Result<Vec<AttachedFile>> {
        let files = self.attached_files(from.space).await?;
        let files = shoal_protocol::files::selected(&files, from.names, from.ids)?;
        match self.running(daemon, to).await? {
            Running::Here => {
                let files = files.into_iter().map(kept_copy).collect::<Result<_>>()?;
                (self.add_attached_files(daemon, to, files, attacher)).await
            }
            Running::Elsewhere(machine, to) => {
                send_files(daemon, &machine, &to, &files, attacher).await
            }
        }
    }

    /// Attach `files`, which are on this machine, to `space`, here or on
    /// the machine it runs on, which this machine uploads each to as
    /// `caller`.
    pub async fn add_files_anywhere(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        files: Vec<NewFile>,
        caller: &Caller,
    ) -> Result<Vec<AttachedFile>> {
        match self.running(daemon, space).await? {
            Running::Here => {
                let attacher = self.attacher(daemon, caller).await;
                (self.add_attached_files(daemon, space, files, &attacher)).await
            }
            Running::Elsewhere(machine, space) => {
                upload_files(daemon, &machine, &space, &files, caller).await
            }
        }
    }

    /// Refuses a space neither this machine nor the hub lists.
    async fn running(&self, daemon: &dyn Daemon, space: &SpaceSelector) -> Result<Running> {
        let missing = match self.space(space).await {
            Ok(_) => return Ok(Running::Here),
            Err(missing) => missing,
        };
        let Some((machine, listed)) = daemon.hub().machine_of(space).await? else {
            return Err(missing);
        };
        let space = SpaceSelector::id(&listed.space.id);
        Ok(Running::Elsewhere(Box::new(machine), space))
    }

    /// Answers `request_id` first, which asks for the file, then again once
    /// it has come whole and is attached, with its record. Holds `guard`
    /// until then.
    pub async fn receive_attached_file(
        &self,
        daemon: &dyn Daemon,
        mut stream: UnixStream,
        request_id: u64,
        received: Received,
        guard: OperationGuard,
    ) -> Result<()> {
        protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
        let body = match self.take_file(daemon, &mut stream, received).await {
            Ok(files) => Body::AttachedFiles(files),
            Err(error) => daemon.operations().failure(&error),
        };
        protocol::write(&mut stream, &Response::new(request_id, body)).await?;
        drop(guard);
        Ok(())
    }

    /// Waits until no other file is being received.
    async fn take_file(
        &self,
        daemon: &dyn Daemon,
        stream: &mut UnixStream,
        received: Received,
    ) -> Result<Vec<AttachedFile>> {
        let _receiving = self.receiving.lock().await;
        let staged = Staged::prepare(&self.paths.state, &received)?;
        receive_whole(stream, &staged.path, received.bytes).await?;
        let file = NewFile {
            path: staged.path.clone(),
            title: received.title,
        };
        let (space, source) = (&received.space, received.origin.source());
        (self.add_files_as(daemon, space, vec![file], &received.attached_by, source)).await
    }
}

/// Where a received file waits until it is attached: a copy in a directory
/// of its source's space and record, an upload in one for all uploads, so
/// that its path, which decides with its bytes whether adding it again
/// keeps one copy, is the same each time. Dropping it deletes the file.
struct Staged {
    directory: PathBuf,
    path: PathBuf,
}

impl Staged {
    /// Callers hold [`Spaces::receiving`], so whatever else is in `state`'s received
    /// files was left by a receiving that a crash ended, and goes.
    fn prepare(state: &Path, received: &Received) -> Result<Self> {
        let root = state.join(RECEIVED);
        if let Err(error) = std::fs::remove_dir_all(&root)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).with_context(|| format!("delete {}", root.display()));
        }
        let directory = match &received.origin {
            Origin::Copied { source, record } => {
                root.join(source.as_str()).join(record.to_string())
            }
            Origin::Uploaded(_) => root.join(UPLOADED),
        };
        std::fs::create_dir_all(&directory)
            .with_context(|| format!("create {}", directory.display()))?;
        let path = directory.join(file_name(&received.name)?);
        Ok(Self { directory, path })
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.directory) {
            crate::log!("received file not deleted: {error:#}");
        }
    }
}

/// The file as `files add` takes it: Shoal's copy here, with its title.
fn kept_copy(file: &AttachedFile) -> Result<NewFile> {
    let path = file
        .path()
        .with_context(|| format!("{} is kept {}, not here", file.name, file.copy.label()))?;
    Ok(NewFile {
        path: path.to_path_buf(),
        title: file.title.clone(),
    })
}

/// Send each file to `machine`, which attaches it to `space`; their records
/// as this machine reads them.
async fn send_files(
    daemon: &dyn Daemon,
    machine: &Member,
    space: &SpaceSelector,
    files: &[&AttachedFile],
    attacher: &Attacher,
) -> Result<Vec<AttachedFile>> {
    let mut added = Vec::with_capacity(files.len());
    for &file in files {
        let copy = kept_copy(file)?;
        let receive = FileMethod::ReceiveFile {
            space: space.clone(),
            name: file.name.clone(),
            bytes: file.bytes,
            source: file.space.id.clone(),
            record: file.id,
            title: copy.title,
            attached_by: attacher.clone(),
        };
        let operation = Operation::File(receive);
        let sent = (daemon.relay())
            .deliver_file(machine, operation, Caller::root(), &copy.path)
            .await
            .with_context(|| format!("machine {} could not take {}", machine.name, file.name))?;
        added.extend(records_kept_on(machine, sent)?);
    }
    Ok(added)
}

/// Upload each of `files` to `machine`, which attaches it to `space` as
/// `caller` sent it; their records as this machine reads them.
async fn upload_files(
    daemon: &dyn Daemon,
    machine: &Member,
    space: &SpaceSelector,
    files: &[NewFile],
    caller: &Caller,
) -> Result<Vec<AttachedFile>> {
    ensure!(!files.is_empty(), "give the files to add");
    files.iter().try_for_each(NewFile::check)?;
    let mut added = Vec::with_capacity(files.len());
    for file in files {
        let name = file_name(&file.path.to_string_lossy())?.to_owned();
        let upload = FileMethod::UploadFile {
            space: space.clone(),
            name: name.clone(),
            bytes: std::fs::metadata(&file.path)?.len(),
            title: file.title.clone(),
            source: UploadSource::Added,
        };
        let operation = Operation::File(upload);
        let sent = (daemon.relay())
            .deliver_file(machine, operation, caller, &file.path)
            .await
            .with_context(|| format!("machine {} could not take {name}", machine.name))?;
        added.extend(records_kept_on(machine, sent)?);
    }
    Ok(added)
}

/// The records `sent`, another machine's answer to a file it took, gives,
/// as this machine reads them.
fn records_kept_on(machine: &Member, sent: Body) -> Result<Vec<AttachedFile>> {
    let Body::AttachedFiles(mut records) = sent else {
        return Err(anyhow!(
            "machine {} answered a file with {sent:?}",
            machine.name
        ));
    };
    (records.iter_mut()).for_each(|record| record.copy.kept_on(&machine.name));
    Ok(records)
}

/// Read into the new file `path` until the sender ends its side, which an
/// interrupted sending ends too; refuses a file that came without all its
/// `bytes`.
async fn receive_whole(stream: &mut UnixStream, path: &Path, bytes: u64) -> Result<()> {
    crate::carried_commits::receive_file(stream, path).await?;
    let received = std::fs::metadata(path)?.len();
    ensure!(
        received == bytes,
        "{} arrived with {received} of its {bytes} bytes",
        path.display()
    );
    Ok(())
}

/// The last part of `name`, which a sender may give as a path.
fn file_name(name: &str) -> Result<&str> {
    Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("{name} names no file"))
}

#[cfg(test)]
mod tests;
