//! The files of one copy as the decisions see them: each a path with its
//! content, which Git stores and the link carries as bytes.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::file_sync::{Blob, BlobBytes, SentFile, Version};

use super::records::Content;
use crate::git::synced_files::{self, Replacing, Scan};

pub(super) type Contents = BTreeMap<String, Content>;

/// The files of `scan` whose content differs from `tree`. A file the scan
/// leaves out keeps what `tree` has, as for one too large, and so does one
/// that left the scan while it is still there, as for one ignored since:
/// only a file that is gone is deleted.
pub(super) async fn changed(path: &Path, tree: &str, scan: &Scan) -> Result<Contents> {
    let differing = synced_files::differing(path, tree, &scan.tree).await?;
    let mut changed = Contents::new();
    for file in differing {
        let left_the_scan = file.new.is_none() && synced_files::still_there(path, &file.path)?;
        if !scan.holds_unchanged(&file.path) && !left_the_scan {
            changed.insert(file.path, file.new);
        }
    }
    Ok(changed)
}

/// The paths of the files `tree` holds.
pub(super) async fn paths(path: &Path, tree: &str) -> Result<Vec<String>> {
    synced_files::paths(path, tree).await
}

/// What `tree` holds at each of `paths`.
pub(super) async fn at<'a>(
    path: &Path,
    tree: &str,
    paths: impl IntoIterator<Item = &'a String>,
) -> Result<Contents> {
    let paths: Vec<&str> = paths.into_iter().map(String::as_str).collect();
    let mut held = synced_files::blobs_at(path, tree, &paths).await?;
    Ok((paths.into_iter())
        .map(|file| (file.to_owned(), held.remove(file)))
        .collect())
}

/// `tree` with each of `contents`.
pub(super) async fn with(path: &Path, tree: &str, contents: &Contents) -> Result<String> {
    let files: Vec<(&str, Option<&Blob>)> = (contents.iter())
        .map(|(file, content)| (file.as_str(), content.as_ref()))
        .collect();
    synced_files::with_files(path, tree, &files).await
}

/// Writes each of `contents` where the file still holds one of the
/// contents `replaceable` gives it, as `tree`, which holds them all, has
/// them. Answers the files that hold their new content now.
pub(super) async fn write(
    path: &Path,
    tree: &str,
    contents: &Contents,
    replaceable: impl Fn(&str) -> Vec<Content>,
) -> Result<BTreeSet<String>> {
    let files: Vec<Replacing> = (contents.iter())
        .map(|(file, content)| Replacing {
            path: file.clone(),
            new: content.clone(),
            replaces: replaceable(file),
        })
        .collect();
    synced_files::write(path, tree, &files).await
}

/// Each content with its bytes, which the other copy stores.
pub(super) async fn bytes_of(
    path: &Path,
    contents: &Contents,
) -> Result<BTreeMap<String, Option<BlobBytes>>> {
    let ids: Vec<&str> = (contents.values().flatten())
        .map(|blob| blob.id.as_str())
        .collect();
    let read = synced_files::read(path, &ids).await?;
    let mut sent = BTreeMap::new();
    for (file, content) in contents {
        let bytes = match content {
            None => None,
            Some(blob) => {
                let bytes = (read.get(&blob.id).cloned())
                    .with_context(|| format!("the repository lacks blob {}", blob.id))?;
                Some(BlobBytes {
                    blob: blob.clone(),
                    bytes,
                })
            }
        };
        sent.insert(file.clone(), bytes);
    }
    Ok(sent)
}

/// Stores the bytes another copy sent, in one Git process, and answers
/// with the content each is, in order. A blob whose bytes hash otherwise is
/// refused.
pub(super) async fn store(path: &Path, sent: &[Option<&BlobBytes>]) -> Result<Vec<Content>> {
    let bytes: Vec<&[u8]> = (sent.iter().flatten())
        .map(|sent| sent.bytes.as_slice())
        .collect();
    let mut ids = synced_files::store(path, &bytes).await?.into_iter();
    let mut stored = Vec::new();
    for sent in sent {
        let Some(sent) = sent else {
            stored.push(None);
            continue;
        };
        let id = ids
            .next()
            .context("git stored fewer blobs than were sent")?;
        ensure!(
            id == sent.blob.id,
            "the bytes sent as blob {} hash to {id}",
            sent.blob.id
        );
        stored.push(Some(sent.blob.clone()));
    }
    Ok(stored)
}

/// Each file with its content at its version, and the content's bytes, to
/// send, read in one Git process.
pub(super) async fn sent_files(
    path: &Path,
    files: Vec<(String, Content, Version)>,
) -> Result<Vec<SentFile>> {
    let contents: Contents = (files.iter())
        .map(|(file, content, _)| (file.clone(), content.clone()))
        .collect();
    let bytes = bytes_of(path, &contents).await?;
    Ok((files.into_iter())
        .map(|(file, _, version)| SentFile {
            content: bytes.get(&file).cloned().flatten(),
            path: file,
            version,
        })
        .collect())
}
