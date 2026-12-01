//! Reading an attached file where it is kept: on this machine, or on another
//! one through the hub, into a copy this machine keeps for it.
use std::{
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use shoal_protocol::files::{AttachedFile, KeptCopy};
use shoal_protocol::space_names::SpaceSelector;

use crate::cli::context::Context;
use crate::client::files::FileRead;
use crate::fetched_copies;

pub(super) async fn read(ctx: &Context, file: &AttachedFile) -> Result<FileRead> {
    let space = SpaceSelector::id(&file.space.id);
    crate::client::files::read(&ctx.paths, space, file.id).await
}

/// The file as this machine keeps it, at [`local_path`].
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

/// Fetch the file from the machine that keeps it into the directory where
/// this machine keeps such copies, replacing an earlier one; its path.
async fn fetch(ctx: &Context, file: &AttachedFile) -> Result<PathBuf> {
    let space = SpaceSelector::id(&file.space.id);
    let directory = crate::client::files::fetched_directory(&ctx.paths, space).await?;
    let name = Path::new(&file.name)
        .file_name()
        .context("the file has no name")?;
    let path = directory.join(file.id.to_string()).join(name);
    write_fetched(&path, read(ctx, file).await?).await?;
    Ok(path)
}

/// Write what `read` brings to `path`, which takes it only once it has
/// come whole, stamped as fetched.
async fn write_fetched(path: &Path, read: FileRead) -> Result<()> {
    let parent = path.parent().context("a fetched file has a directory")?;
    std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let partial = parent.join(fetched_copies::FETCHING);
    let mut out =
        File::create(&partial).with_context(|| format!("create {}", partial.display()))?;
    write_all(read, &mut out, &partial).await?;
    std::fs::rename(&partial, path).with_context(|| format!("write {}", path.display()))?;
    fetched_copies::stamp(path).with_context(|| format!("stamp {}", path.display()))
}

/// Write what `read` brings to `out`, the file at `shown`.
pub(super) async fn write_all(mut read: FileRead, out: &mut File, shown: &Path) -> Result<()> {
    while let Some(bytes) = read.next().await? {
        out.write_all(&bytes)
            .with_context(|| format!("write {}", shown.display()))?;
    }
    Ok(())
}
