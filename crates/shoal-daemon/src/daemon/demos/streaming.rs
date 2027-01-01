use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use shoal_demos::connect;
use shoal_protocol::{
    attaching::Terminal,
    demos::{Kind, Running},
    protocol::{self, Body, Response},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};
use tokio::net::{TcpStream, UnixStream};

use crate::{
    daemon::{
        Manager,
        answer::OperationGuard,
        scope::Caller,
        viewer_terminals::{Reports, ViewerTerminal},
    },
    refusal::{Reason, Refusal},
    workers::{Worker, internal_command},
};

const SCOPE_CHECK_INTERVAL: Duration = Duration::from_secs(1);

pub(crate) struct OpenDemo {
    demo: Running,
    shown: Shown,
}

enum Shown {
    Port(TcpStream),
    Terminal(Box<ViewerTerminal>),
}

impl Manager {
    pub(crate) async fn open_demo(
        &self,
        selector: &SpaceSelector,
        name: &str,
        terminal: &Terminal,
        caller: &Caller,
    ) -> Result<OpenDemo> {
        crate::demos::validate_name(name)?;
        let running = self.demos.list(self, Some(selector)).await?;
        let Some(mut demo) = running.into_iter().find(|demo| demo.launch.name == name) else {
            let message = format!("space {selector} has no running demo {name}");
            return Err(Refusal::new(Reason::NotFound, message).into());
        };
        let shown = match demo.kind {
            Kind::Terminal => {
                let terminal = self.show_terminal_demo(&demo, terminal).await?;
                Shown::Terminal(Box::new(terminal))
            }
            Kind::Server | Kind::Web | Kind::Simulator => {
                Shown::Port(self.connect_demo(&mut demo, caller).await?)
            }
        };
        Ok(OpenDemo { demo, shown })
    }

    async fn connect_demo(&self, demo: &mut Running, caller: &Caller) -> Result<TcpStream> {
        let name = &demo.launch.name;
        let port = match demo.kind {
            Kind::Server | Kind::Web => demo.launch.port(),
            Kind::Simulator => {
                let port = self.demos.open_viewer(self, demo, caller).await?;
                demo.viewer = demo.launch.viewer(Some(port));
                Some(port)
            }
            Kind::Terminal => None,
        };
        let Some(port) = port else {
            let message = format!("demo {name} serves on no port");
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        connect(port)
            .await
            .with_context(|| format!("demo {name} takes no connection on port {port}"))
            .map_err(|error| Refusal::wrap(Reason::NotReady, error))
    }

    async fn show_terminal_demo(
        &self,
        demo: &Running,
        terminal: &Terminal,
    ) -> Result<ViewerTerminal> {
        let place = &demo.launch.origin;
        let machine = self.hub.machine_name(self).await;
        let place_json = serde_json::to_string(place)?;
        let worker = Worker::ShowDemo {
            name: &demo.launch.name,
            place: &place_json,
            machine: &machine,
            app: terminal.app(place.host),
        };
        let argv = internal_command(&self.paths, false, worker)?;
        ViewerTerminal::start(&argv, terminal, &self.paths.home, Reports::No)
    }

    pub(crate) async fn relay_demo(
        self: Arc<Self>,
        stream: UnixStream,
        id: u64,
        (open, scope): (OpenDemo, Option<ScopeToken>),
        startup: OperationGuard,
    ) -> Result<()> {
        let OpenDemo { demo, shown } = open;
        let answer = (id, Body::Demo(Box::new(demo)));
        let revoked = self.scope_revoked(scope.as_ref());
        match shown {
            Shown::Port(connection) => {
                relay_port(stream, answer, connection, revoked, startup).await
            }
            Shown::Terminal(terminal) => {
                let manager = self.clone();
                (manager.relay_viewer_terminal(stream, answer, *terminal, revoked, startup)).await
            }
        }
    }

    async fn scope_revoked(&self, scope: Option<&ScopeToken>) {
        let mut checks = tokio::time::interval(SCOPE_CHECK_INTERVAL);
        loop {
            checks.tick().await;
            if let Ok(false) = self.coordination.still_scoped(self, scope).await {
                return;
            }
        }
    }
}

async fn relay_port(
    mut stream: UnixStream,
    (id, answer): (u64, Body),
    mut connection: TcpStream,
    revoked: impl Future<Output = ()>,
    startup: OperationGuard,
) -> Result<()> {
    protocol::write(&mut stream, &Response::new(id, answer)).await?;
    drop(startup);
    tokio::select! {
        _ = tokio::io::copy_bidirectional(&mut stream, &mut connection) => {}
        () = revoked => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests;
