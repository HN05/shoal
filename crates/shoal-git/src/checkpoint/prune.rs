use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Result, ensure};
use gix::ObjectId;

use crate::{bounded, isolated_command, run_isolated};

pub struct Scan {
    repo: PathBuf,
    expire: String,
    started: SystemTime,
    heads: Vec<String>,
    candidates: HashSet<ObjectId>,
}

async fn expiry(repo: &Path) -> Result<String> {
    let value = run_isolated(
        repo,
        &[
            "config",
            "--default",
            "2.weeks.ago",
            "--get",
            "gc.pruneExpire",
        ],
    )
    .await?;
    Ok(value.trim().to_owned())
}

// Bound argv even in a repository with hundreds of thousands of refs.
// Other histories stay in the final walk.
async fn protected_heads(repo: &Path) -> Result<Vec<String>> {
    if run_isolated(repo, &["rev-parse", "--is-shallow-repository"])
        .await?
        .trim()
        != "false"
    {
        return Ok(Vec::new());
    }
    let refs = run_isolated(
        repo,
        &[
            "for-each-ref",
            "--count=1024",
            "--format=%(objectname)",
            "refs/heads",
            "refs/remotes",
            "refs/shoal/checkpoints",
        ],
    )
    .await?;
    Ok(refs.lines().map(str::to_owned).collect())
}

pub async fn scan(repo: &Path) -> Result<Option<Scan>> {
    let expire = expiry(repo).await?;
    if expire.eq_ignore_ascii_case("never") {
        return Ok(None);
    }
    let heads = protected_heads(repo).await?;
    let started = SystemTime::now();
    let mut command = isolated_command(repo);
    command
        .args([
            "--no-replace-objects",
            "prune",
            "--dry-run",
            &format!("--expire={expire}"),
            "--",
        ])
        .args(&heads);
    let listing = bounded(command).output().await?;
    let candidates: HashSet<_> = listing.lines().filter_map(candidate).collect();
    Ok((!candidates.is_empty()).then(|| Scan {
        repo: repo.to_owned(),
        expire,
        started,
        heads,
        candidates,
    }))
}

fn candidate(line: &str) -> Option<ObjectId> {
    let (name, kind) = line.split_once(' ')?;
    matches!(kind, "commit" | "tree" | "blob" | "tag")
        .then(|| ObjectId::from_hex(name.as_bytes()).ok())?
}

impl Scan {
    pub async fn recheck(mut self) -> Result<Deletion> {
        ensure!(
            expiry(&self.repo).await? == self.expire,
            "gc.pruneExpire changed during pruning"
        );
        let mut command = isolated_command(&self.repo);
        command.args([
            "--no-replace-objects",
            "rev-list",
            "--objects",
            "--no-object-names",
            "--all",
            "--reflog",
            "--indexed-objects",
            "--stdin",
        ]);
        // Git marked these exact heads and their ancestry reachable even
        // if their refs moved during the scan.
        let exclusions: String = self.heads.iter().map(|id| format!("^{id}\n")).collect();
        let output = bounded(command).input(exclusions).checked().await?;
        ensure!(
            output.stderr.is_empty(),
            "Git could not verify reachable objects: {}",
            shoal_subprocess::diagnostic(&output.stderr)
        );
        for line in output
            .stdout
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
        {
            self.candidates.remove(&ObjectId::from_hex(line)?);
        }
        Ok(Deletion {
            objects: crate::git_path(&self.repo, "objects").await?,
            started: self.started,
            candidates: self.candidates,
        })
    }
}

pub struct Deletion {
    objects: PathBuf,
    started: SystemTime,
    candidates: HashSet<ObjectId>,
}

impl Deletion {
    pub fn apply(self) -> Result<()> {
        for id in self.candidates {
            let name = id.to_string();
            let path = self.objects.join(&name[..2]).join(&name[2..]);
            let metadata = match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                result => result?,
            };
            if metadata.is_file() && metadata.modified()? < self.started {
                match fs::remove_file(path) {
                    Err(error) if error.kind() == ErrorKind::NotFound => (),
                    result => result?,
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
