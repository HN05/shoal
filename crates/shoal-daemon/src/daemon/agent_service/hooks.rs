//! The hooks spaces run around their agents.
use crate::agent::Agent;
use crate::daemon::Manager;
use crate::hooks::HookKind;
use crate::model::Space;
use crate::model::Workspace;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Hooks;
use std::path::PathBuf;

impl Hooks for Manager {
    fn run_agent_exit_hook<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.spaces
                .run_agent_exit_hook(self, space, agent, exit_code, complete),
        )
    }

    fn workspace_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        Box::pin(self.spaces.workspace_hook(self, workspace, kind))
    }
}
