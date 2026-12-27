//! The settings outside commits that decide how Git merges and prints patches.
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{env, fsutil::off_runtime, reader};

/// Config sections that decide no merge or patch. Each new workspace writes
/// them, which would forget every answer.
const PASSED_OVER: [&str; 2] = ["branch", "remote"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Fingerprint(u64);

pub(super) async fn fingerprint(repo: &Path) -> Result<Fingerprint> {
    reader::read(repo, in_process, by_git).await
}

fn in_process(repo: &gix::Repository) -> Result<Fingerprint> {
    let config = repo.config_snapshot();
    let sections = (config.plumbing().sections())
        .filter(|section| decides(&section.header().name().to_string()))
        .map(|section| section.to_bstring().to_vec());
    let attributes = config.trusted_path("core.attributesFile")?;
    Ok(hashed(sections, repo.common_dir(), attributes))
}

async fn by_git(repo: &Path) -> Result<Fingerprint> {
    let listed = crate::run(repo, &["config", "--null", "--list"]).await?;
    let mut attributes = crate::command(repo);
    attributes.args(["config", "--type=path", "--get", "core.attributesFile"]);
    // `git config` exits 1 when the key is not set.
    let attributes = crate::output_unless(attributes, 1).await?;
    let attributes = attributes.map(|path| PathBuf::from(path.trim_end_matches('\n')));
    let common = crate::common_dir(repo).await?;
    off_runtime::run(move || {
        let entries = (listed.split('\0'))
            .filter(|entry| decides(entry.split('.').next().unwrap_or_default()))
            .map(|entry| entry.as_bytes().to_vec());
        Ok(hashed(entries, &common, attributes))
    })
    .await
}

fn decides(section: &str) -> bool {
    !(PASSED_OVER.iter()).any(|passed_over| section.eq_ignore_ascii_case(passed_over))
}

fn hashed(
    config: impl Iterator<Item = Vec<u8>>,
    common: &Path,
    attributes: Option<PathBuf>,
) -> Fingerprint {
    let mut hasher = DefaultHasher::new();
    config.for_each(|entry| entry.hash(&mut hasher));
    let of_user = attributes.or_else(|| env::git::user_attributes().map(Path::to_owned));
    for file in [Some(common.join("info/attributes")), of_user] {
        let contents = file.and_then(|file| std::fs::read(file).ok());
        contents.hash(&mut hasher);
    }
    Fingerprint(hasher.finish())
}

#[cfg(test)]
mod tests;
