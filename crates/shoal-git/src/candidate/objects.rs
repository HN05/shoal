//! A repository's objects, read and written by Git commands that take no
//! configuration, attributes or replace refs from the machine, so that every
//! machine builds the same objects. A merge reads only the attributes of the
//! tree it names.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use shoal_refs::CommitId;
use tokio::process::Command;

use crate::fsutil::off_runtime;

pub(crate) struct Objects {
    /// An empty Git directory, which holds no config, attributes or refs.
    scratch: tempfile::TempDir,
    directory: PathBuf,
}

impl Objects {
    pub(crate) async fn open(repo: &Path) -> Result<Self> {
        let common = crate::common_dir(repo).await?;
        let format = crate::run_isolated(&common, &["rev-parse", "--show-object-format"]).await?;
        let scratch = off_runtime::run(|| Ok(tempfile::tempdir()?)).await?;
        let mut init = unconfigured(scratch.path());
        let format = format!("--object-format={}", format.trim());
        init.args(["init", "--quiet", "--bare", "--template=", &format, "."]);
        (crate::bounded(init).output().await).context("create an empty Git directory")?;
        Ok(Self {
            scratch,
            directory: common.join("objects"),
        })
    }

    pub(crate) fn git(&self) -> Command {
        let mut command = unconfigured(self.scratch.path());
        command
            .env("GIT_DIR", self.scratch.path())
            .env("GIT_OBJECT_DIRECTORY", &self.directory);
        command
    }

    pub(crate) async fn output(&self, args: &[&str]) -> Result<String> {
        let mut command = self.git();
        command.args(args);
        crate::output(command).await
    }

    /// Whether `a` and `b` share any history.
    pub(super) async fn related(&self, a: &CommitId, b: &CommitId) -> Result<bool> {
        let mut command = self.git();
        command.args(["merge-base", a.as_str(), b.as_str()]);
        Ok(crate::output_unless(command, 1).await?.is_some())
    }

    pub(super) async fn tree_of(&self, commit: &CommitId) -> Result<String> {
        let tree = format!("{commit}^{{tree}}");
        let args = ["rev-parse", "--verify", "--end-of-options", &tree];
        Ok(self.output(&args).await?.trim().to_owned())
    }

    pub(crate) async fn close(self) -> Result<()> {
        off_runtime::run(move || Ok(self.scratch.close()?)).await
    }
}

fn unconfigured(directory: &Path) -> Command {
    let mut command = crate::isolated_command(directory);
    command
        .args(["-c", "core.attributesFile=/dev/null"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1");
    command
}
