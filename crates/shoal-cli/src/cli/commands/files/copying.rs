//! `shoal files cp`: copies of a space's attached files that the caller
//! owns, read where each is kept.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::files::AttachedFile;
use shoal_protocol::space_names::SpaceSelector;

use super::fetching;
use crate::cli::{args::coordination::FilesCpArgs, context::CommandContext};

/// Writes no file unless it may write them all.
pub(in crate::cli::commands) async fn copy(
    ctx: &CommandContext<FilesCpArgs>,
    space: SpaceSelector,
    wanted: Vec<String>,
    directory: Option<PathBuf>,
    overwrite: bool,
) -> Result<i32> {
    let directory = match directory {
        Some(directory) => directory,
        None => std::env::current_dir().context("read the current directory")?,
    };
    let files = crate::client::files::list(space).send(&ctx.paths).await?;
    let selected = shoal_protocol::files::selected(&files, &wanted)?;
    let copies = destinations(&selected, &directory, overwrite)?;
    let mut written = Vec::with_capacity(copies.len());
    for (file, path) in copies {
        write_copy(ctx, file, &path, overwrite).await?;
        written.push(path);
    }
    ctx.show(written, |written| {
        for path in written {
            outln!("{}", path.display());
        }
    })?;
    Ok(0)
}

/// Where each file goes in `directory`, by its name. Refuses two files of
/// one name, and unless `overwrite`, a path that exists.
fn destinations<'a>(
    files: &[&'a AttachedFile],
    directory: &Path,
    overwrite: bool,
) -> Result<Vec<(&'a AttachedFile, PathBuf)>> {
    let mut copies: Vec<(&AttachedFile, PathBuf)> = Vec::with_capacity(files.len());
    for &file in files {
        let name = Path::new(&file.name)
            .file_name()
            .with_context(|| format!("{} names no file", file.name))?;
        let path = directory.join(name);
        ensure!(
            !copies.iter().any(|(_, taken)| *taken == path),
            "two files are named {}; name each by its record ID",
            file.name
        );
        ensure!(
            overwrite || !path.exists(),
            "{} exists; pass --force to overwrite it",
            path.display()
        );
        copies.push((file, path));
    }
    Ok(copies)
}

/// Write the file's bytes to `path`, which takes them only once they have
/// come whole.
async fn write_copy(
    ctx: &CommandContext<FilesCpArgs>,
    file: &AttachedFile,
    path: &Path,
    overwrite: bool,
) -> Result<()> {
    let directory = path.parent().context("a copy has a directory")?;
    let mut partial = tempfile::NamedTempFile::new_in(directory)
        .with_context(|| format!("create a file in {}", directory.display()))?;
    let read = fetching::read(ctx, file)
        .await
        .with_context(|| format!("could not read {} {}", file.name, file.copy.label()))?;
    fetching::write_all(read, partial.as_file_mut(), path).await?;
    // A file that appeared since `destinations` looked stays.
    let persisted = match overwrite {
        true => partial.persist(path),
        false => partial.persist_noclobber(path),
    };
    persisted.with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests;
