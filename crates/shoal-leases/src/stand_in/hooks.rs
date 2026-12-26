use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::{
    daemon::Hooks,
    hooks::{Hook, HookKind},
    model::Workspace,
};

pub(crate) struct StandInHook {
    pub(crate) executable: PathBuf,
    pub(crate) fails: bool,
    /// The agent that wakes while the hook runs.
    pub(crate) wakes: Option<SpaceId>,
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
        let hook = hook.expect("a configured hook");
        if let Some(space) = &hook.wakes {
            self.asleep.lock().unwrap().remove(space);
        }
        let fails = hook.fails;
        self.hooks_run.lock().unwrap().push(executable.to_owned());
        Box::pin(async move {
            ensure!(!fails, "the hook failed");
            Ok(())
        })
    }
}
