//! The versions code references keep stay reachable under one ref per
//! space, since a ref per blob would slow every Git command that lists refs.
use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use shoal_refs::CommitId;

use super::{reader, refs, run_isolated, temporary_index::TemporaryIndex};

const REFS: &str = "refs/shoal/threads/";

pub fn reference(space: &str) -> String {
    format!("{REFS}{space}")
}

/// The versions each space's ref keeps, sorted, by space. One read covers
/// every ref, since expiry asks for all of them while it holds the gates.
pub async fn kept_by_space(repo: &Path) -> Result<BTreeMap<String, Vec<String>>> {
    let git = async |repo: &Path| {
        let mut by_space = BTreeMap::new();
        for listed in refs::list(repo, &[REFS]).await? {
            if let Some(space) = listed.name.strip_prefix(REFS) {
                by_space.insert(space.to_owned(), kept(repo, &listed.name).await?);
            }
        }
        Ok(by_space)
    };
    reader::read(repo, kept_in_process, git).await
}

fn kept_in_process(repo: &gix::Repository) -> Result<BTreeMap<String, Vec<String>>> {
    let mut by_space = BTreeMap::new();
    for mut reference in repo.references()?.prefixed(REFS)?.flatten() {
        let name = reference.name().as_bstr().to_string();
        let Some(space) = name.strip_prefix(REFS) else {
            continue;
        };
        let mut blobs = Vec::new();
        for entry in reference.peel_to_tree()?.iter() {
            blobs.push(entry?.oid().to_string());
        }
        blobs.sort();
        by_space.insert(space.to_owned(), blobs);
    }
    Ok(by_space)
}

pub async fn kept(repo: &Path, reference: &str) -> Result<Vec<String>> {
    if !super::ref_exists(repo, reference).await? {
        return Ok(Vec::new());
    }
    let tree = run_isolated(repo, &["ls-tree", "--object-only", reference]).await?;
    let mut blobs: Vec<String> = tree.lines().map(str::to_owned).collect();
    blobs.sort();
    Ok(blobs)
}

pub async fn write(repo: &Path, contents: impl Into<Vec<u8>>) -> Result<String> {
    let mut command = super::isolated_command(repo);
    command.args(["hash-object", "-w", "--no-filters", "--stdin"]);
    let blob = super::bounded(command).input(contents).output().await?;
    Ok(blob.trim().to_owned())
}

pub async fn read(repo: &Path, blob: &str) -> Result<String> {
    run_isolated(repo, &["cat-file", "blob", blob]).await
}

pub async fn hash(worktree: &Path, paths: &[&str]) -> Result<Vec<String>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let args = [&["hash-object", "--no-filters", "--"][..], paths].concat();
    let blobs = run_isolated(worktree, &args).await?;
    Ok(blobs.lines().map(str::to_owned).collect())
}

pub async fn keep(repo: &Path, reference: &str, blobs: &[String]) -> Result<bool> {
    let mut wanted = blobs.to_vec();
    wanted.sort();
    wanted.dedup();
    let kept = kept(repo, reference).await?;
    if kept == wanted {
        return Ok(false);
    }
    // A version the repository lost stays lost. Keeping it would fail the
    // ref's tree, and with it every later keep of the space's versions.
    let present = present(repo, &wanted).await?;
    if kept == present {
        return Ok(false);
    }
    point(repo, reference, &present).await?;
    Ok(true)
}

async fn present(repo: &Path, blobs: &[String]) -> Result<Vec<String>> {
    if blobs.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = super::isolated_command(repo);
    command.args(["cat-file", "--batch-check=%(objectname)"]);
    let listed = super::bounded(command)
        .input(blobs.join("\n") + "\n")
        .output()
        .await?;
    // A missing object's line is its name followed by ` missing`.
    Ok((listed.lines())
        .filter(|line| !line.contains(' '))
        .map(str::to_owned)
        .collect())
}

async fn point(repo: &Path, reference: &str, blobs: &[String]) -> Result<()> {
    if blobs.is_empty() {
        run_isolated(repo, &["update-ref", "-d", reference]).await?;
        return Ok(());
    }
    let entries: String = (blobs.iter())
        .map(|blob| format!("100644 blob {blob}\t{blob}\n"))
        .collect();
    let mut command = super::isolated_command(repo);
    command.arg("mktree");
    let tree = super::bounded(command).input(entries).output().await?;
    let index = TemporaryIndex::empty(repo)?;
    let message = "Versions of the code Shoal's threads point at";
    let commit = index
        .run(&["commit-tree", tree.trim(), "-m", message])
        .await?;
    run_isolated(repo, &["update-ref", reference, commit.trim()]).await?;
    Ok(())
}

pub async fn renamed(
    worktree: &Path,
    commit: &CommitId,
    path: &str,
    blob: &str,
) -> Result<Option<String>> {
    let before = TemporaryIndex::empty(worktree)?;
    before.run(&["read-tree", commit.as_str()]).await?;
    let entry = format!("100644,{blob},{path}");
    before
        .run(&["update-index", "--add", "--cacheinfo", &entry])
        .await?;
    let before = before.run(&["write-tree"]).await?;
    let now = TemporaryIndex::copy_of(worktree).await?.tree().await?;
    let renames = run_isolated(
        worktree,
        &[
            "diff-tree",
            "-r",
            "-z",
            "--name-status",
            "--find-renames",
            "--diff-filter=R",
            before.trim(),
            &now,
            "--",
        ],
    )
    .await?;
    // Each rename is its status, its old path and its new path.
    let fields: Vec<&str> = renames.split('\0').collect();
    Ok((fields.as_chunks::<3>().0.iter())
        .find(|[_, from, _]| *from == path)
        .map(|[_, _, to]| (*to).to_owned()))
}

#[cfg(test)]
mod tests;
