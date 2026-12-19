use anyhow::Result;
use shoal_protocol::{
    demos::{Launch, Screen, last_lines, validate_name},
    space_names::SpaceSelector,
};

use crate::{
    Demos,
    daemon::Daemon,
    records,
    refusal::{Reason, Refusal},
};

impl Demos {
    pub async fn screen(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        name: &str,
        lines: usize,
    ) -> Result<Screen> {
        let launch = self.running_launch(daemon, workspace, name).await?;
        let screen = daemon.hosts().demo_screen(&launch).await?;
        Ok(Screen {
            name: launch.name,
            screen: last_lines(&screen, lines).unwrap_or_default(),
        })
    }

    pub async fn send_keys(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        name: &str,
        keys: &str,
    ) -> Result<()> {
        let launch = self.running_launch(daemon, workspace, name).await?;
        daemon.hosts().send_demo_keys(&launch, keys).await
    }

    async fn running_launch(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        name: &str,
    ) -> Result<Launch> {
        validate_name(name)?;
        let space = daemon.spaces().space(workspace).await?;
        let launch = records::named_launch(&self.store.state(), &space.id, name);
        launch.ok_or_else(|| {
            let message = format!("{} has no running demo {name}", space.name);
            Refusal::new(Reason::NotFound, message).into()
        })
    }
}
