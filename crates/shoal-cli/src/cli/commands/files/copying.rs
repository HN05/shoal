use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use shoal_protocol::files::AttachedFile;
use shoal_protocol::space_names::SpaceSelector;

use super::fetching;
use crate::cli::{args::coordination::FilesCpArgs, context::CommandContext};
use crate::file_copies::{self, Copying};

/// The files a copy takes: those of `names`, and those of record `ids`;
/// all of them when both are empty.
pub(in crate::cli::commands) struct Selection {
    pub names: Vec<String>,
    pub ids: Vec<i64>,
}

/// Writes no file unless it may write them all.
pub(in crate::cli::commands) async fn copy(
    ctx: &CommandContext<FilesCpArgs>,
    space: SpaceSelector,
    selection: Selection,
    directory: Option<PathBuf>,
    overwrite: bool,
) -> Result<i32> {
    let directory = match directory {
        Some(directory) => directory,
        None => std::env::current_dir().context("read the current directory")?,
    };
    let Selection { names, ids } = selection;
    let files = crate::client::files::selected(&ctx.paths, space, &names, &ids).await?;
    let copies = file_copies::destinations(&files, &directory, overwrite, "--force")?;
    let mut written = Vec::with_capacity(copies.len());
    for (file, path) in copies {
        written.push(write_copy(ctx, file, &path, overwrite).await?);
    }
    ctx.show(written, |written| {
        for path in written {
            outln!("{}", path.display());
        }
    })?;
    Ok(0)
}

async fn write_copy(
    ctx: &CommandContext<FilesCpArgs>,
    file: &AttachedFile,
    path: &Path,
    overwrite: bool,
) -> Result<PathBuf> {
    let mut copying = Copying::create(path, overwrite)?;
    let read = fetching::read(ctx, file)
        .await
        .with_context(|| format!("could not read {} {}", file.name, file.copy.label()))?;
    read.write_to(&mut copying).await?;
    copying.finish()
}
