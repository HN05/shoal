//! The hooks of the spaces a test records, which configure none.
use std::path::PathBuf;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::hooks::HookKind;
use shoal_daemon_base::Absent;
use shoal_protocol::agent::Agent;
use shoal_protocol::model::{Space, Workspace};

use super::Recorded;
use crate::daemon::Hooks;

impl Hooks for Recorded {
    fn workspace_hook<'a>(
        &'a self,
        _: &'a Workspace,
        _: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        Box::pin(async { Ok(None) })
    }

    fn run_agent_exit_hook<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.run_agent_exit_hook(space, agent, exit_code, complete)
    }
}
