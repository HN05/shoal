//! The hooks a test configures, in a worktree that is the workspace's own.
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;

use super::Recorded;
use crate::{
    daemon::Hooks,
    hooks::{Hook, HookKind},
    model::Workspace,
};

/// A configured hook, and whether running it fails.
pub(crate) struct StandInHook {
    pub(crate) executable: PathBuf,
    pub(crate) fails: bool,
}

impl Hooks for Recorded {
    fn hook<'a>(
        &'a self,
        _workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        let hooks = self.hooks.lock().unwrap();
        let executable = hooks.get(&kind).map(|hook| hook.executable.clone());
        Box::pin(async move { Ok(executable) })
    }

    fn verify_worktree<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn run_hook<'a>(
        &'a self,
        _workspace: &'a Workspace,
        _hook: Hook<'a>,
        executable: &'a Path,
    ) -> BoxFuture<'a, Result<()>> {
        let hooks = self.hooks.lock().unwrap();
        let hook = hooks.values().find(|hook| hook.executable == executable);
        let fails = hook.expect("a configured hook").fails;
        self.hooks_run.lock().unwrap().push(executable.to_owned());
        Box::pin(async move {
            ensure!(!fails, "the hook failed");
            Ok(())
        })
    }
}
