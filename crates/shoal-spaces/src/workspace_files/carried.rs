//! The attached files a package carries to the machine its space goes on on.
//! See `docs/design/moves.md`.
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::gates;
use shoal_ids::space_ids::SpaceId;
use shoal_store::space_files::SpaceFileRow;
use shoal_store::{State, Write};

use super::layout::{self, Layout};
use super::records::{self, Arrival};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{RemovedSpace, Space};
use crate::transfer::{CarriedFile, PackagedFile};

/// Files opened to go in a package, and what it leaves out.
#[derive(Default)]
pub struct Packed {
    pub files: Vec<(PackagedFile, File)>,
    pub warnings: Vec<String>,
}

/// The files attached to `space`, and those other spaces attached to the posts
/// of its threads, which its package carries too.
pub fn carried(state: &State, space: &SpaceId) -> Vec<SpaceFileRow> {
    let own = shoal_store::space_files::files_of(state, space);
    let posted = (crate::threads::carried::posted_files(state, space).into_iter())
        .filter_map(|file| shoal_store::space_files::file(state, file))
        .filter(|file| file.space_id != *space);
    own.into_iter().chain(posted).cloned().collect()
}

/// Opened before the package lists them, so a copy that cannot be read is left
/// out with a warning rather than failing the package.
pub fn open(rows: Vec<SpaceFileRow>) -> Packed {
    let mut packed = Packed::default();
    for row in rows {
        match open_copy(&row) {
            Ok(opened) => packed.files.push(opened),
            Err(error) => packed.warnings.push(format!(
                "left out the attached file {} of {}: {error:#}",
                row.record.name, row.record.space
            )),
        }
    }
    packed
}

fn open_copy(row: &SpaceFileRow) -> Result<(PackagedFile, File)> {
    let shown = row.path.display();
    let place = layout::place(&row.path)
        .with_context(|| format!("{shown} is not where Shoal keeps attached files"))?;
    let copy = File::open(&row.path).with_context(|| format!("read {shown}"))?;
    let metadata = copy.metadata()?;
    ensure!(metadata.is_file(), "{shown} is not a file");
    let file = PackagedFile {
        id: row.id,
        place,
        source: row.record.source,
        title: row.record.title.clone(),
        bytes: metadata.len(),
        created_at: row.record.created_at,
        attached_by: row.attached_by.clone().into(),
        session: row.session.clone().map(Into::into),
    };
    Ok((file, copy))
}

/// The copies an import put in place, which no machine's sweep deletes while
/// the gate is held.
pub struct KeptArrivals {
    pub files: Vec<Arrival>,
    layout: Layout,
    /// Those that replaced no copy of an earlier stay.
    created: Vec<PathBuf>,
    _files: gates::Gate,
}

impl KeptArrivals {
    /// For an import that records nothing. A failure only logs, since the
    /// import's own error is what its caller hears.
    pub async fn discard(self) {
        let Self {
            layout, created, ..
        } = self;
        let deleted = tokio::task::spawn_blocking(move || delete_all(&layout, &created)).await;
        log_undeleted(deleted.map_err(anyhow::Error::from).flatten());
    }
}

fn log_undeleted(deleted: Result<()>) {
    if let Err(error) = deleted {
        crate::log!("attached files of a failed import not deleted: {error:#}");
    }
}

fn delete_all(layout: &Layout, copies: &[PathBuf]) -> Result<()> {
    (copies.iter()).try_for_each(|copy| layout.delete_copy(copy))
}

/// Records the files of `removed`, which arrives as a removed space, so its
/// restore gives them back as after a removal here. A file this machine still
/// keeps from an earlier stay keeps its record, which alerts and threads here
/// name. Returns the record here of each file, by the ID of its record there.
pub fn record_arrived(
    tx: &Write<'_>,
    removed: &RemovedSpace,
    files: Vec<Arrival>,
) -> Result<BTreeMap<i64, i64>> {
    records::arrive(tx, removed, files)
}

impl Spaces {
    /// Refuses a move that would leave behind a file of one of `spaces`, before
    /// it stops anything.
    pub(crate) async fn ensure_files_readable(
        &self,
        spaces: impl Iterator<Item = &Space>,
    ) -> Result<()> {
        let state = self.store.state();
        let files: Vec<SpaceFileRow> = spaces
            .flat_map(|space| shoal_store::space_files::files_of(&state, &space.id))
            .cloned()
            .collect();
        tokio::task::spawn_blocking(move || {
            let unreadable: Vec<String> = (files.iter())
                .filter_map(|file| open_copy(file).err().map(|error| unreadable(file, &error)))
                .collect();
            ensure!(
                unreadable.is_empty(),
                "the move would leave attached files behind. Make each readable again or delete it, then retry:\n  {}",
                unreadable.join("\n  ")
            );
            Ok(())
        })
        .await?
    }

    /// The caller holds the repository's Git gate for a space of one.
    pub(crate) async fn keep_arrivals(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        files: Vec<CarriedFile>,
    ) -> Result<KeptArrivals> {
        let root_dir = removed.root_dir.as_deref();
        let home = (self.home_of(daemon, removed.repository_id.as_ref(), root_dir)).await?;
        let (home, gate) = self.lock_files_home(daemon, &home).await?;
        let (layout, space) = (home.layout(), removed.space_id.clone());
        let placing = layout.clone();
        let (files, created) =
            tokio::task::spawn_blocking(move || place_all(&placing, &space, files))
                .await
                .context("keep the attached files")??;
        Ok(KeptArrivals {
            files,
            layout,
            created,
            _files: gate,
        })
    }
}

fn unreadable(file: &SpaceFileRow, error: &anyhow::Error) -> String {
    // By record, since other files of the space can have the same name.
    format!(
        "{error:#} (shoal files rm --space {} --id {})",
        file.space_id, file.id
    )
}

fn place_all(
    layout: &Layout,
    space: &SpaceId,
    files: Vec<CarriedFile>,
) -> Result<(Vec<Arrival>, Vec<PathBuf>)> {
    let (mut placed, mut created) = (Vec::new(), Vec::new());
    for CarriedFile { file, contents } in files {
        let path = layout.carried_copy(space, file.source, &file.place);
        let new = !path.exists();
        if let Err(error) = place_one(layout, &contents, &path) {
            log_undeleted(delete_all(layout, &created));
            return Err(error);
        }
        if new {
            created.push(path.clone());
        }
        placed.push(Arrival { file, path });
    }
    Ok((placed, created))
}

fn place_one(layout: &Layout, contents: &Path, path: &Path) -> Result<()> {
    layout
        .replace_copy(contents, path)
        .with_context(|| format!("keep {}", path.display()))
}

#[cfg(test)]
mod tests;
