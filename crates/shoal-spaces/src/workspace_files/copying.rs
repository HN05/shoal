//! Adding another space's files to a space, on the machine that keeps
//! them: copies here, or each file sent to the machine of the space that
//! takes it, which records it there.
use crate::Spaces;
use crate::daemon::Daemon;

use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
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

/// Received files come one at a time, since one file that comes twice at
/// once would come to one path.
static RECEIVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A file `ReceiveFile` attaches, as the machine that sends it names it.
pub struct Received {
    pub space: SpaceSelector,
    pub name: String,
    pub bytes: u64,
    pub source: SpaceId,
    pub record: i64,
    pub title: Option<String>,
    pub attached_by: Attacher,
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
        let missing = match self.space(to).await {
            Ok(_) => {
                let files = files.into_iter().map(kept_copy).collect::<Result<_>>()?;
                return (self.add_attached_files(daemon, to, files, attacher)).await;
            }
            Err(missing) => missing,
        };
        let Some((machine, listed)) = daemon.hub().machine_of(to).await? else {
            return Err(missing);
        };
        let to = SpaceSelector::id(&listed.space.id);
        send_files(daemon, &machine, &to, &files, attacher).await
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
        let _receiving = RECEIVING.lock().await;
        let staged = Staged::prepare(&self.paths.state, &received)?;
        receive_whole(stream, &staged.path, received.bytes).await?;
        let file = NewFile {
            path: staged.path.clone(),
            title: received.title,
        };
        let space = &received.space;
        (self.add_attached_files(daemon, space, vec![file], &received.attached_by)).await
    }
}

/// Where a file another machine sends waits until it is attached: in a
/// directory of its source's space and record, so that its path, which
/// decides whether adding it again keeps one copy, is the same each time.
/// Dropping it deletes the file.
struct Staged {
    directory: PathBuf,
    path: PathBuf,
}

impl Staged {
    /// Callers hold [`RECEIVING`], so whatever else is in `state`'s received
    /// files was left by a receiving that a crash ended, and goes.
    fn prepare(state: &Path, received: &Received) -> Result<Self> {
        let root = state.join(RECEIVED);
        if let Err(error) = std::fs::remove_dir_all(&root)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).with_context(|| format!("delete {}", root.display()));
        }
        let directory = (root.join(received.source.as_str())).join(received.record.to_string());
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
        let Body::AttachedFiles(mut records) = sent else {
            return Err(anyhow!(
                "machine {} answered a file with {sent:?}",
                machine.name
            ));
        };
        (records.iter_mut()).for_each(|record| record.copy.kept_on(&machine.name));
        added.extend(records);
    }
    Ok(added)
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
