#[cfg(not(target_arch = "wasm32"))]
mod forwarding;

#[cfg(not(target_arch = "wasm32"))]
pub use forwarding::{Forward, forward, start_viewer};
use shoal_protocol::attaching::Terminal;
use shoal_protocol::demos::{DemoUse, Kind, Running, Start};
use shoal_protocol::sessions::Origin;

use anyhow::{Result, bail};
use tokio::io::BufReader;

use crate::connection::Stream;

use crate::attaching::{Keys, Screen, split};
use crate::connection::{Daemon, Prepared, await_reply, open_buffered, request};
use crate::leases::Acquisition;
use shoal_protocol::protocol::DemoMethod;
use shoal_protocol::space_names::SpaceSelector;

pub async fn running(
    daemon: &impl Daemon,
    workspace: Option<SpaceSelector>,
    purpose: DemoUse,
) -> Result<Vec<Running>> {
    request(daemon, listing(workspace, purpose)).await
}

pub fn screen(
    workspace: SpaceSelector,
    name: String,
    lines: usize,
) -> Prepared<shoal_protocol::demos::Screen> {
    Prepared::new(DemoMethod::ReadDemoScreen {
        workspace,
        name,
        lines,
    })
}

pub fn send_keys(workspace: SpaceSelector, name: String, keys: String) -> Prepared<()> {
    Prepared::new(DemoMethod::SendDemoKeys {
        workspace,
        name,
        keys,
    })
}

pub fn listed(workspace: SpaceSelector, purpose: DemoUse) -> Prepared<Vec<Running>> {
    Prepared::new(listing(Some(workspace), purpose))
}

fn listing(workspace: Option<SpaceSelector>, purpose: DemoUse) -> DemoMethod {
    DemoMethod::ListDemos { workspace, purpose }
}

/// Start the demo `start` asks for in `workspace`, in place of the running
/// demo of its name, once it runs or failed to start; busy or waiting for
/// an approval when what its preset needs is. The request is sent again
/// across a daemon restart, which finds the start it began.
pub async fn start(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    start: Start,
) -> Result<Acquisition<Box<Running>>> {
    let method = || DemoMethod::StartDemo {
        workspace: workspace.clone(),
        start: start.clone(),
    };
    Acquisition::try_from(await_reply(daemon, method, false).await?)
}

pub async fn record_place(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    launch: String,
    place: Origin,
) -> Result<()> {
    let method = DemoMethod::RecordDemoPlace {
        workspace,
        launch,
        place,
    };
    request(daemon, method).await
}

pub async fn fail_start(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    launch: String,
    error: String,
) -> Result<()> {
    let method = DemoMethod::FailDemoStart {
        workspace,
        launch,
        error,
    };
    request(daemon, method).await
}

pub async fn stop(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    name: Option<String>,
) -> Result<()> {
    request(daemon, DemoMethod::StopDemos { workspace, name }).await
}

/// A stream to a running demo: the demo it opened to, and the connection
/// that carries the demo's bytes both ways from then on, as a TCP
/// connection to a `server` or `web` demo's port does.
pub struct DemoStream {
    pub demo: Running,
    pub connection: BufReader<Stream>,
}

/// Fails at once when the daemon refuses, as for a demo outside the
/// caller's scope, one that takes no connection, such as a simulator demo
/// whose viewer is off, or one on a machine that is offline.
pub async fn open_stream(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    name: String,
) -> Result<DemoStream> {
    open(daemon, workspace, name, Terminal::default()).await
}

async fn open(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    name: String,
    terminal: Terminal,
) -> Result<DemoStream> {
    let method = DemoMethod::OpenDemoStream {
        workspace,
        name,
        terminal,
    };
    let (connection, body) = open_buffered(daemon, method).await?;
    Ok(DemoStream {
        demo: *Box::<Running>::try_from(body)?,
        connection,
    })
}

pub struct TerminalStream {
    pub demo: Running,
    pub screen: Screen,
    pub keys: Keys,
}

/// [`open_stream`] for a terminal demo, shown on a terminal made like
/// `terminal` on its machine, whose frames it reads and writes; fails for
/// a demo of another kind.
pub async fn open_terminal(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    name: String,
    terminal: Terminal,
) -> Result<TerminalStream> {
    let DemoStream { demo, connection } = open(daemon, workspace, name, terminal).await?;
    if demo.kind != Kind::Terminal {
        bail!(
            "demo {} is a {} demo, not a terminal",
            demo.launch.name,
            demo.kind
        );
    }
    let (screen, keys) = split(connection);
    Ok(TerminalStream { demo, screen, keys })
}
