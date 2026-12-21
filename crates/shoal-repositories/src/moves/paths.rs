use std::path::{Path, PathBuf};

use shoal_protocol::model::Repository;

fn rebased(path: &Path, source: &Path, destination: &Path) -> PathBuf {
    match path.strip_prefix(source) {
        Ok(inside) if inside.as_os_str().is_empty() => destination.to_owned(),
        Ok(inside) => destination.join(inside),
        Err(_) => path.to_owned(),
    }
}

/// A local registration's source names its checkout, perhaps spelled
/// differently, so it takes the checkout's new path; a URL source stays.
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
