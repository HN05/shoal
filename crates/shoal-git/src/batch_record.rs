//! A merge queue's batch record: a commit on the batch's tip with an empty
//! tree and a message the caller writes. Its fixed author, committer and date
//! make the same record the same commit on every machine. See "Merge queue
//! candidates" in `docs/design/git.md`.
use std::path::Path;

use anyhow::{Context, Result, ensure};
use shoal_refs::CommitId;

use crate::candidate::objects::Objects;

const SIGNATURE: &str = "Shoal <shoal@invalid> 0 +0000";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub tip: CommitId,
    pub message: String,
}

pub async fn write(repo: &Path, tip: &CommitId, message: &str) -> Result<CommitId> {
    let objects = Objects::open(repo).await?;
    let written = written(&objects, tip, message).await;
    objects.close().await?;
    written.context("write the batch record")
}

/// The record `commit`, which `repo` must hold.
pub async fn read(repo: &Path, commit: &CommitId) -> Result<Record> {
    let objects = Objects::open(repo).await?;
    let object = objects
        .output(&["cat-file", "commit", commit.as_str()])
        .await;
    objects.close().await?;
    parsed(&object?).with_context(|| format!("read batch record {commit}"))
}

async fn written(objects: &Objects, tip: &CommitId, message: &str) -> Result<CommitId> {
    let tree = hashed(objects, "tree", String::new()).await?;
    let object = format!(
        "tree {tree}\nparent {tip}\nauthor {SIGNATURE}\ncommitter {SIGNATURE}\n\n{message}"
    );
    Ok(hashed(objects, "commit", object).await?.into())
}

async fn hashed(objects: &Objects, kind: &str, object: String) -> Result<String> {
    let mut command = objects.git();
    command.args(["hash-object", "-t", kind, "-w", "--stdin"]);
    let id = crate::bounded(command).input(object).output().await?;
    Ok(id.trim().to_owned())
}

fn parsed(object: &str) -> Result<Record> {
    let (headers, message) = (object.split_once("\n\n")).context("the commit has no message")?;
    let mut parents = headers
        .lines()
        .filter_map(|line| line.strip_prefix("parent "));
    let tip = parents.next().context("the record names no tip")?;
    ensure!(parents.next().is_none(), "the record has several parents");
    Ok(Record {
        tip: tip.into(),
        message: message.to_owned(),
    })
}

#[cfg(test)]
mod tests;
