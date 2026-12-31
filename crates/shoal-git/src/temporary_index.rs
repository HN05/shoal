use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_protocol::edits::LeftOut;
use tokio::process::Command;

use super::{isolated_command_without_submodules, left_out};

pub(super) struct TemporaryIndex<'a> {
    worktree: &'a Path,
    _dir: tempfile::TempDir,
    index: PathBuf,
}

impl<'a> TemporaryIndex<'a> {
    /// A copy of the worktree's index, which keeps paths staged despite
    /// ignore rules.
    pub(super) async fn copy_of(worktree: &'a Path) -> Result<Self> {
        let index = Self::empty(worktree)?;
        let own = super::git_path(worktree, "index").await?;
        std::fs::copy(own, &index.index).context("copy the worktree's index")?;
        Ok(index)
    }

    pub(super) fn empty(worktree: &'a Path) -> Result<Self> {
        let dir = tempfile::tempdir().context("create a temporary index directory")?;
        let index = dir.path().join("index");
        Ok(Self {
            worktree,
            _dir: dir,
            index,
        })
    }

    /// The tree of every file in the worktree, ignored ones excepted unless
    /// staged, and those [`left_out`](super::left_out) leaves out.
    pub(super) async fn tree(&self) -> Result<String> {
        Ok(self.tree_leaving_out().await?.0)
    }

    pub(super) async fn tree_leaving_out(&self) -> Result<(String, LeftOut)> {
        let left_out = left_out::stage(self.worktree, |args| self.command(args)).await?;
        let tree = self.run(&["write-tree"]).await?.trim().to_owned();
        Ok((tree, left_out))
    }

    pub(super) async fn run(&self, args: &[&str]) -> Result<String> {
        super::output(self.command(args)).await
    }

    pub(super) async fn run_with_input(&self, args: &[&str], input: Vec<u8>) -> Result<String> {
        super::bounded(self.command(args))
            .input(input)
            .output()
            .await
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = isolated_command_without_submodules(self.worktree);
        command
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_AUTHOR_NAME", "Shoal")
            .env("GIT_AUTHOR_EMAIL", "shoal@localhost")
            .env("GIT_COMMITTER_NAME", "Shoal")
            .env("GIT_COMMITTER_EMAIL", "shoal@localhost")
            .args(args);
        command
    }
}
