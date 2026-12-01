//! Forwarding a `server`, `web` or `simulator` demo, which may run on
//! another machine, to a loopback port of this one. See
//! `docs/design/demos.md`.
use anyhow::{Context as _, Result, bail};
use shoal_protocol::demos::{Kind, Running};
use shoal_protocol::space_names::SpaceSelector;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
};

use super::open_stream;
use crate::connection::Daemon;

/// A demo forwarded to a port of this machine's loopback, which serves no
/// connection until [`Forward::serve`] runs and listens until it ends.
pub struct Forward<D> {
    /// The demo as it was when the forward began.
    pub demo: Running,
    /// The port of this machine's loopback it listens on.
    pub port: u16,
    /// Where the user reaches the demo here: a simulator demo's viewer, a
    /// web demo's URL, otherwise its address.
    pub location: String,
    listener: TcpListener,
    daemon: D,
}

/// Forward `demo` to the loopback, on the port the demo serves on when it
/// is free here, else on any port. A simulator demo's viewer starts first,
/// and the forward reaches the viewer. Refused for a terminal demo, which
/// serves on no port.
pub async fn forward<D: Daemon>(daemon: D, demo: Running) -> Result<Forward<D>> {
    let (demo, port) = served(&daemon, demo).await?;
    let listener = listen(port).await?;
    let port = listener.local_addr()?.port();
    let location = demo.forwarded_location(port);
    let location = location.with_context(|| format!("demo {} has no address", demo.launch.name))?;
    Ok(Forward {
        demo,
        port,
        location,
        listener,
        daemon,
    })
}

impl<D: Daemon + Clone + Send + 'static> Forward<D> {
    /// Relay each connection to the port to the demo, both ways, until the
    /// future is dropped, which closes the port and every relay. A
    /// connection that fails reaches `on_failure` and ends alone.
    pub async fn serve(self, mut on_failure: impl FnMut(anyhow::Error)) -> Result<()> {
        let mut relays = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => {
                    let (connection, _) = accepted.context("accept a connection")?;
                    relays.spawn(relay(self.daemon.clone(), self.space(), self.name(), connection));
                }
                Some(relayed) = relays.join_next() => match relayed {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => on_failure(error),
                    Err(join) => on_failure(join.into()),
                },
            }
        }
    }

    fn space(&self) -> SpaceSelector {
        SpaceSelector::id(&self.demo.workspace_id)
    }

    fn name(&self) -> String {
        self.demo.launch.name.clone()
    }
}

/// Start the viewer of the simulator demo `demo`, wherever it runs, by
/// opening a stream to it: the demo as it is then, and the port the viewer
/// serves on there.
pub async fn start_viewer(daemon: &impl Daemon, demo: &Running) -> Result<(Running, u16)> {
    let name = demo.launch.name.clone();
    let space = SpaceSelector::id(&demo.workspace_id);
    let opened = open_stream(daemon, space, name.clone()).await?;
    let port = opened.demo.viewer.as_ref().and_then(|viewer| viewer.port);
    let port = port.with_context(|| format!("demo {name} has no viewer"))?;
    Ok((opened.demo, port))
}

/// The demo as it serves, and the port it serves on on its machine.
async fn served(daemon: &impl Daemon, demo: Running) -> Result<(Running, u16)> {
    let port = match demo.kind {
        Kind::Server | Kind::Web => demo.launch.port(),
        Kind::Simulator => return start_viewer(daemon, &demo).await,
        Kind::Terminal => bail!("demo {} is a terminal demo", demo.launch.name),
    };
    let port = port.with_context(|| format!("demo {} has no port", demo.launch.name))?;
    Ok((demo, port))
}

async fn listen(port: u16) -> Result<TcpListener> {
    match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => Ok(listener),
        Err(_) => (TcpListener::bind(("127.0.0.1", 0)).await)
            .context("listen on a port of this machine's loopback"),
    }
}

async fn relay(
    daemon: impl Daemon,
    space: SpaceSelector,
    name: String,
    mut connection: TcpStream,
) -> Result<()> {
    let mut stream = open_stream(&daemon, space, name.clone()).await?;
    tokio::io::copy_bidirectional(&mut connection, &mut stream.connection)
        .await
        .with_context(|| format!("relay a connection to demo {name}"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
