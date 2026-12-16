//! What starting a demo needs of the rest of the daemon: the space's
//! settings, its simulator, its coordinator and the worker that places the
//! demo through a terminal host.
use shoal_protocol::references::WrittenIn;
use std::process::Stdio;

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::allocation::Allocation;
use shoal_daemon_base::callers::Caller;
use shoal_demos::daemon::{Alerts, Hosts, Placement, Settings, Simulators};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::Launch;
use shoal_protocol::sim::{SimRequest, Simulator};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    config::Effective,
    daemon::Manager,
    model::Space,
    protocol::AlertTarget,
    workers::{Worker, detached_command, internal_command},
};

impl Settings for Manager {
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings(self, space))
    }
}

impl Simulators for Manager {
    fn lease_simulator<'a>(
        &'a self,
        workspace: &'a SpaceId,
        request: SimRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Allocation<Box<Simulator>>>> {
        Box::pin(async move {
            let workspace = SpaceSelector::id(workspace);
            (self.leases)
                .acquire_simulator(self, &workspace, request, caller)
                .await
        })
    }
}

impl Alerts for Manager {
    fn send_up<'a>(&'a self, caller: &'a Caller, message: String) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            (self.coordination)
                .send_alert(
                    self,
                    caller,
                    AlertTarget::Up,
                    message,
                    Vec::new(),
                    &WrittenIn::HERE,
                )
                .await?;
            Ok(())
        })
    }
}

impl Hosts for Manager {
    /// A test daemon's faked workers place nothing.
    fn place_demo(&self, placement: Placement) -> Result<()> {
        if self.operations.fakes() {
            return Ok(());
        }
        let demo = serde_json::to_string(&placement.demo)?;
        let command: Vec<_> = placement.command.into_iter().map(Into::into).collect();
        let worker = Worker::PlaceDemo {
            workspace: &placement.workspace,
            demo: &demo,
            command: &command,
        };
        let argv = internal_command(&self.paths, false, worker)?;
        let mut command = detached_command(&argv);
        crate::terminal::apply_start_environment(command.as_std_mut(), &placement.env);
        let mut child = command
            .current_dir(&self.paths.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("start the worker that places the demo")?;
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(())
    }

    fn demo_screen<'a>(&'a self, launch: &'a Launch) -> BoxFuture<'a, Result<String>> {
        Box::pin(crate::terminal::demo_screen(launch))
    }

    fn send_demo_keys<'a>(
        &'a self,
        launch: &'a Launch,
        keys: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(crate::terminal::send_demo_keys(launch, keys))
    }
}
