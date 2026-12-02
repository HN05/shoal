//! Where a moved repository's recorded paths point once its directory
//! moved.
use std::path::{Path, PathBuf};

use shoal_protocol::model::Repository;

/// `path` with the directory `source` it is or lies in replaced by
/// `destination`, and any other path unchanged.
fn rebased(path: &Path, source: &Path, destination: &Path) -> PathBuf {
    match path.strip_prefix(source) {
        Ok(inside) if inside.as_os_str().is_empty() => destination.to_owned(),
        Ok(inside) => destination.join(inside),
        Err(_) => path.to_owned(),
    }
}

/// `repository` once its directory moved from `source` to `destination`:
/// its checkout and workspaces' directory there. A local registration's
/// source names its checkout, perhaps spelled differently, so it takes the
/// checkout's new path; a URL source stays.
pub fn moved(mut repository: Repository, source: &Path, destination: &Path) -> Repository {
    let checkout_moved = repository.path.starts_with(source);
    repository.path = rebased(&repository.path, source, destination);
    repository.workspaces_dir = rebased(&repository.workspaces_dir, source, destination);
    if checkout_moved && repository.source.starts_with('/') {
        repository.source = repository.path.to_string_lossy().into_owned();
    }
    repository
}

#[cfg(test)]
mod tests;
