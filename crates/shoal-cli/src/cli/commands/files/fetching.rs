use std::path::PathBuf;

use anyhow::{Context as _, Result};
use shoal_protocol::files::{AttachedFile, KeptCopy};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::context::Context;
use crate::client::files::FileRead;
use crate::fetched_copies::Fetching;

pub(super) async fn read(ctx: &Context, file: &AttachedFile) -> Result<FileRead> {
    let space = SpaceSelector::id(&file.space.id);
    crate::client::files::read(&ctx.paths, space, file.id).await
}

pub(super) async fn kept_here(ctx: &Context, mut file: AttachedFile) -> Result<AttachedFile> {
    let path = local_path(ctx, &file).await?;
    file.copy = KeptCopy::Here { path };
    Ok(file)
}

/// The path of this machine's copy of the file: Shoal's own, or else one
/// fetched from the machine that keeps it.
pub(super) async fn local_path(ctx: &Context, file: &AttachedFile) -> Result<PathBuf> {
    if let Some(path) = file.path() {
        return Ok(path.to_path_buf());
    }
    (fetch(ctx, file).await)
        .with_context(|| format!("could not fetch {} {}", file.name, file.copy.label()))
}

async fn fetch(ctx: &Context, file: &AttachedFile) -> Result<PathBuf> {
    let space = SpaceSelector::id(&file.space.id);
    let directory = crate::client::files::fetched_directory(&ctx.paths, space).await?;
    let read = read(ctx, file).await?;
    let mut fetching = Fetching::create(&directory, file)?;
    read.write_to(&mut fetching).await?;
    fetching.finish()
}
