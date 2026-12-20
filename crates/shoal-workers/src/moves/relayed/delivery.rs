//! A package's file is created before anything ends on the machine that holds
//! it.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::client::connection::CommandPaths;
use shoal_core::transfer::{MoveDestination, MoveOrder, SpaceMoved, package_name};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{protocol::HeldPackageOf, space_names::SpaceSelector};

pub(super) struct Reserved {
    pub(super) id: SpaceId,
    path: PathBuf,
    file: std::fs::File,
}

impl Reserved {
    /// Creates none when one cannot be created.
    pub(super) fn all(destination: &MoveDestination, ids: &[SpaceId]) -> Result<Vec<Self>> {
        let mut reserved = Vec::new();
        for id in ids {
            match Self::new(destination, id) {
                Ok(file) => reserved.push(file),
                Err(error) => {
                    reserved.into_iter().for_each(Self::remove);
                    return Err(error);
                }
            }
        }
        Ok(reserved)
    }

    fn new(destination: &MoveDestination, id: &SpaceId) -> Result<Self> {
        let path = match destination {
            MoveDestination::File { path } | MoveDestination::Client { path } => path.clone(),
            MoveDestination::Directory { path } => {
                std::fs::create_dir_all(path)
                    .with_context(|| format!("create the directory {}", path.display()))?;
                path.join(package_name(id))
            }
            _ => bail!("only a move to files reads its packages from another machine"),
        };
        let file = std::fs::File::create_new(&path)
            .with_context(|| format!("create {}; choose another file", path.display()))?;
        let id = id.clone();
        Ok(Self { id, path, file })
    }

    pub(super) fn remove(self) {
        let _ = std::fs::remove_file(&self.path);
    }

    fn discard(self, error: anyhow::Error) -> anyhow::Error {
        self.remove();
        error
    }
}

/// Writes the package, then ends the space there, unless it `stays` there, as a
/// copy's space or a removed space's record does. When `order` streams its file
/// to the command, the command ends it once copied.
pub(super) async fn deliver(
    paths: &CommandPaths,
    order: &MoveOrder,
    (mut packed, stays): (SpaceMoved, bool),
    reserved: Reserved,
) -> Result<SpaceMoved> {
    let selector = SpaceSelector::id(&packed.id);
    let file = take_package(
        paths,
        selector.clone(),
        held_package_of(&packed, stays)?,
        reserved,
    )
    .await?;
    let streamed = matches!(order.destination, MoveDestination::Client { .. });
    if !stays && !streamed {
        let ticket =
            (packed.ticket.clone()).context("the machine that packed it named no move to end")?;
        let removal =
            match crate::client::transfer::end_moved(paths, selector, (ticket, None)).await {
                Ok(removal) => removal,
                Err(error) => {
                    let space = crate::client::spaces::shown(paths, &packed.id).await;
                    return Err(error.context(both_places(&file, &space)));
                }
            };
        packed.removal = Some(removal);
    }
    packed.file = Some(file);
    Ok(packed)
}

/// A package that does not arrive whole leaves no file, and gives a move back
/// there, where the space stays with its agents' restores queued.
async fn take_package(
    paths: &CommandPaths,
    space: SpaceSelector,
    of: HeldPackageOf,
    mut reserved: Reserved,
) -> Result<PathBuf> {
    let reading = crate::client::transfer::read_held_package;
    let Err(error) = reading(paths, space.clone(), of.clone(), &mut reserved.file).await else {
        return Ok(reserved.path);
    };
    if let HeldPackageOf::Move(ticket) = of
        && let Err(released) =
            crate::client::transfer::release_held_move(paths, space, ticket).await
    {
        super::super::warn(&format!("warning: {released:#}"));
    }
    let error =
        error.context("the archive transfer failed. The space remains on the source machine");
    Err(reserved.discard(error))
}

fn held_package_of(packed: &SpaceMoved, stays: bool) -> Result<HeldPackageOf> {
    if stays {
        return Ok(HeldPackageOf::Copy);
    }
    let ticket = packed.ticket.clone();
    let ticket = ticket.context("the machine that packed it named no move to read")?;
    Ok(HeldPackageOf::Move(ticket))
}

fn both_places(file: &Path, space: &SpaceSelector) -> String {
    format!(
        "Shoal saved {space} to {} but could not remove the original. Verify that the archive contains all your changes. Only then run shoal rm {space} on the source machine to remove the original",
        file.display()
    )
}
