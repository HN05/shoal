//! The package a move holds for what reads it: the joined machine that
//! started it, over a stream of the hub's links, or the command that copies
//! it to its standard output. A copy's package,
//! and that of a removed space's record, which no move record keeps, waits
//! apart until its reader reads it, or as long as a move waits for its
//! reader.
use crate::Spaces;
use crate::fsutil::off_runtime;
use crate::scope::Caller;
use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{
    protocol::{self, Body, HeldPackageOf, Response},
    space_names::SpaceSelector,
};
use tokio::{io::AsyncWriteExt as _, net::UnixStream};

use crate::{
    frames::OperationGuard,
    log,
    protocol::operations::OperationSpec,
    spaces::HELD_FOR_READER,
    transfer::{MovePhase, MoveRecord, held_copies, package_name},
};

/// Open, with its size and what keeps it until it is read.
pub struct HeldPackage {
    file: File,
    size: u64,
    kept: Kept,
}

enum Kept {
    /// The recorded move `ticket` of the space, under a claim of the
    /// move's step, which keeps Shoal from finishing the move while it is
    /// read.
    Move {
        claim: Claim,
        space: SpaceId,
        ticket: MoveTicket,
    },
    /// Nothing: a copy's package, whose file its reader took on opening it,
    /// so no other reader takes it too.
    Copy,
}

impl Spaces {
    /// The package `of` names: a copy's, or that of the recorded move its
    /// ticket names.
    pub async fn held_package(
        &self,
        selector: &SpaceSelector,
        of: &HeldPackageOf,
    ) -> Result<HeldPackage> {
        match of {
            HeldPackageOf::Copy => self.held_copy(selector).await,
            HeldPackageOf::Move(ticket) => self.held_move_package(selector, ticket).await,
        }
    }

    /// Under a claim of the move's step, once the worker that packed it,
    /// or another read, released theirs.
    async fn held_move_package(
        &self,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<HeldPackage> {
        let (claim, record) = self.claim_held_move(selector, ticket).await?;
        let path = (record.destination).package(&record.space, &self.paths.move_packages());
        let (file, size) = open_package(path).await?;
        let (space, ticket) = (record.space, record.ticket);
        Ok(HeldPackage {
            file,
            size,
            kept: Kept::Move {
                claim,
                space,
                ticket,
            },
        })
    }

    /// The move `ticket` of `selector` that holds its package for what
    /// reads it, under a claim of the move's step. Reads it again under the
    /// claim: a step that held it meanwhile, such as a finisher, may have
    /// ended the move, and a later move of the space taken its place.
    async fn claim_held_move(
        &self,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<(Claim, MoveRecord)> {
        let record = self.held_move(selector, ticket).await?;
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [record.space.as_str()]);
        let claim = self.claims.take(wanted).await?;
        let record = self.held_move(selector, ticket).await?;
        Ok((claim, record))
    }

    /// Also the package of the space's record once it is removed. Takes the
    /// package: its file goes once open, whether or not the read ends whole,
    /// since its reader cannot read it again.
    async fn held_copy(&self, selector: &SpaceSelector) -> Result<HeldPackage> {
        let id = self.live_or_removed_id(selector).await?;
        let path = held_copies(&self.paths.move_packages()).join(package_name(&id));
        let (file, size) = (take_package(path).await).with_context(|| {
            format!("no copy of space {selector} waits here for another machine")
        })?;
        Ok(HeldPackage {
            file,
            size,
            kept: Kept::Copy,
        })
    }

    /// One this machine has neither of is refused as absent, which the
    /// machine that has it answers for.
    async fn live_or_removed_id(&self, selector: &SpaceSelector) -> Result<SpaceId> {
        let absent = match self.space(selector).await {
            Ok(space) => return Ok(space.id),
            Err(absent) => absent,
        };
        match self.removed_space(selector).await {
            Ok(removed) => Ok(removed.space_id),
            Err(_) => Err(absent),
        }
    }

    /// Those no machine read within [`HELD_FOR_READER`] of their writing, as
    /// when the machine that started the copy went.
    pub async fn forget_unread_copies(&self) -> Result<()> {
        let directory = held_copies(&self.paths.move_packages());
        let cutoff = SystemTime::now() - HELD_FOR_READER;
        off_runtime::run_io(move || remove_written_before(&directory, cutoff)).await
    }

    /// The machine that started it could not take the package. Nothing of it
    /// is left here, so Shoal finishes the move as one that packed only, and
    /// the space stays here with its agents' restores queued.
    pub async fn release_held_move(
        &self,
        selector: &SpaceSelector,
        ticket: &MoveTicket,
    ) -> Result<()> {
        // After a read of it that broke off ends here.
        let (claim, mut record) = self.claim_held_move(selector, ticket).await?;
        self.record_unread_move(&record.space, ticket).await?;
        record.phase = MovePhase::Packing;
        let spaces = [record.space.clone()];
        let spec = OperationSpec::FinishMove {
            record: Box::new(record),
        };
        // The finisher takes the claim over, so no step moves the move on
        // between this and its start.
        let started = self.spawn_under(claim, &spaces, spec, (None, Caller::root()));
        started.await.map(drop)
    }

    /// The move `ticket` of `selector`, whose package what reads it, a
    /// joined machine or the command, may still read.
    async fn held_move(&self, selector: &SpaceSelector, ticket: &MoveTicket) -> Result<MoveRecord> {
        let space = self.space(selector).await?;
        let record = self.move_record(&space.id).await?;
        match record {
            Some(record)
                if record.destination.read_by_its_starter() && record.ticket == *ticket =>
            {
                Ok(record)
            }
            _ => bail!("no move of space {selector} holds its package for what reads it"),
        }
    }

    /// Answers with the size first, then writes the bytes.
    pub async fn send_held_package(
        &self,
        mut stream: UnixStream,
        request_id: u64,
        package: HeldPackage,
        guard: OperationGuard,
    ) -> Result<()> {
        let HeldPackage { file, size, kept } = package;
        let sent = send_package(&mut stream, request_id, file, size).await;
        self.package_read(kept, sent.is_ok()).await;
        drop(guard);
        sent
    }

    /// A move waits for its reader to end the space after a whole read.
    async fn package_read(&self, kept: Kept, whole: bool) {
        match kept {
            Kept::Move {
                claim,
                space,
                ticket,
            } if whole => {
                // Its reader writes it where its caller named before it
                // ends the space here.
                if let Err(error) = self.held_package_read(&space, &ticket).await {
                    log!("the move of {space} waits for its reader no longer: {error:#}");
                }
                drop(claim);
            }
            Kept::Move { .. } | Kept::Copy => {}
        }
    }
}

async fn open_package(path: PathBuf) -> Result<(File, u64)> {
    off_runtime::run_io(move || {
        let file = File::open(&path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    })
    .await
}

/// Deletes its file, which the open file still reads.
async fn take_package(path: PathBuf) -> Result<(File, u64)> {
    off_runtime::run_io(move || {
        let file = File::open(&path)?;
        let size = file.metadata()?.len();
        std::fs::remove_file(&path)?;
        Ok((file, size))
    })
    .await
}

/// Answers with `size` first, then writes the bytes.
async fn send_package(
    stream: &mut UnixStream,
    request_id: u64,
    file: File,
    size: u64,
) -> Result<()> {
    let size = Body::HeldPackage(size);
    protocol::write(stream, &Response::new(request_id, size)).await?;
    copy_package(file, stream).await?;
    stream.shutdown().await?;
    Ok(())
}

/// Reads off the runtime.
async fn copy_package(mut file: File, stream: &mut UnixStream) -> Result<()> {
    loop {
        let (read, chunk) = off_runtime::run_io(move || {
            let mut chunk = vec![0; CHUNK];
            let read = file.read(&mut chunk)?;
            chunk.truncate(read);
            Ok((file, chunk))
        })
        .await?;
        if chunk.is_empty() {
            return Ok(());
        }
        file = read;
        stream.write_all(&chunk).await?;
    }
}

const CHUNK: usize = 64 * 1024;

/// Passes over a file its reader took meanwhile.
pub fn remove_written_before(directory: &Path, cutoff: SystemTime) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(directory) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        let removed = match std::fs::metadata(&path).and_then(|file| file.modified()) {
            Ok(written) if written < cutoff => std::fs::remove_file(&path),
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        };
        match removed {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
