//! Rex as a terminal host: a block per place, in a window of its own or
//! splitting the caller's block. Rex sets no environment for a new terminal,
//! so the block runs Shoal's launch step and then the user's shell.
pub(crate) mod groups;
mod home;
pub(crate) mod names;
mod opening;
pub(crate) mod restored;
mod viewer;

use opening::{MissingBlock, open_block, session, start_demo};
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result, bail};
use futures_util::future::BoxFuture;

use super::{
    Demo, Elsewhere, Host, PlaceState, Session, Start, Watched,
    host::{Demos, Places, Sessions, Types, Watches},
    typed::Typed,
};
use crate::{
    config::repo::Placement,
    env::Environment,
    sessions::{
        HostName, Origin, OriginExt as _,
        rex::{Block, Rex as Server},
    },
};

/// Rex serves the blocks it runs Shoal in, and runs windows for a terminal
/// no host serves when it is the default host.
pub(super) struct Rex;

impl Host for Rex {
    fn name(&self) -> HostName {
        HostName::Rex
    }

    /// A Rex block, which names its session and itself.
    fn serves(&self, env: &Environment) -> bool {
        in_rex(env)
    }

    fn same_server(&self, place: &Origin, env: &Environment) -> bool {
        origin(env).is_some_and(|caller| caller.server() == place.server())
    }

    fn dedicated(&self) -> Option<&dyn crate::Dedicated> {
        Some(self)
    }

    fn retry_elsewhere(&self, error: &anyhow::Error) -> bool {
        error.is::<MissingBlock>()
    }

    fn places(&self) -> Option<&dyn Places> {
        Some(self)
    }

    fn watches(&self) -> Option<&dyn Watches> {
        Some(self)
    }

    fn sessions(&self) -> Option<&dyn Sessions> {
        Some(self)
    }

    fn demos(&self) -> Option<&dyn Demos> {
        Some(self)
    }

    fn viewer_app<'a>(&'a self, env: &'a Environment) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let server = Server::here(env).ok()?;
            server.mac_app_label().await.ok().flatten()
        })
    }

    fn types(&self) -> Option<&dyn Types> {
        Some(self)
    }
}

impl Places for Rex {
    fn group<'a>(
        &'a self,
        near: Option<&'a Origin>,
        label: &'a str,
        cwd: &'a Path,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<Option<Origin>>> {
        Box::pin(async move { session(near, label, cwd, env).await.map(Some) })
    }

    fn open<'a>(&'a self, start: &'a Start<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(open_block(start))
    }

    /// A block back at its shell prompt, as it is after the wrapper exits.
    fn run_in_place<'a>(
        &'a self,
        state: &'a Path,
        place: &'a Origin,
        argv: &'a [OsString],
        env: &'a [(&'a str, String)],
        _inherited: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(run_at_prompt(state, place, argv, env))
    }

    fn show<'a>(
        &'a self,
        place: &'a Origin,
        name: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let server = Server::recorded(&place.data)?;
            let block = server
                .block(place.id())
                .await?
                .context("the Rex block is gone")?;
            if let Some(socket) = viewed(&server, place, &block.session, env).await {
                return viewer::show_here(socket, place.id(), name).await;
            }
            reveal(&server, &block, place, name, env).await
        })
    }

    fn show_elsewhere<'a>(
        &'a self,
        place: &'a Origin,
        name: &'a str,
        viewer: &'a Elsewhere<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(reveal_elsewhere(place, name, viewer))
    }

    fn background_places(&self) -> &'static str {
        "Rex blocks"
    }

    fn background_place(&self, _name: &str) -> String {
        "in a background Rex block".into()
    }

    fn origin(&self, env: &Environment) -> Option<Origin> {
        origin(env)
    }

    /// Every block is in a session, which Shoal reads from the block.
    fn in_group(&self, origin: &Origin) -> bool {
        origin.place.is_some() || origin.group.is_some()
    }

    fn place_variables(&self) -> &'static [&'static str] {
        &["REX_BLOCK"]
    }

    fn holds_agents(&self, place: &Origin) -> bool {
        !home::is_home_shell(place)
    }

    fn server_variables(&self) -> &'static [&'static str] {
        &["REX_SERVER", "REX_BIN_DIR"]
    }

    fn names_places(&self) -> bool {
        true
    }

    fn rename_place<'a>(
        &'a self,
        place: &'a Origin,
        expected: Option<&'a str>,
        label: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(rename_block(place, expected, label))
    }
}

/// A block carries no ownership, so only the daemon's record closes it: Rex
/// watches its blocks but closes none itself.
impl Watches for Rex {
    /// Rex reads no agent state, so a block is only open or gone.
    fn place_state<'a>(
        &'a self,
        place: &'a Watched,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<PlaceState>> {
        Box::pin(async move {
            Ok(match Server::here(env)?.block(&place.id).await? {
                Some(_) => PlaceState::Open(None),
                None => PlaceState::Gone,
            })
        })
    }

    /// Rex frees a block a person closed once its undo interval ends, and
    /// only then hangs up its program, so a block its server no longer
    /// knows was closed. A transfer or a lost viewer hangs up nothing, and a
    /// lost server answers nothing.
    fn closed<'a>(&'a self, place: &'a Origin, env: &'a Environment) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let Ok(server) = Server::here(env) else {
                return false;
            };
            matches!(server.block(place.id()).await, Ok(None))
        })
    }
}

impl Sessions for Rex {
    fn session_at<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>> {
        Box::pin(session_at(place))
    }

    fn left_running_at<'a>(
        &'a self,
        place: &'a Origin,
        _session: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let server = Server::recorded(&place.data)?;
            let Some(block) = server.block(place.id()).await? else {
                return Ok(false);
            };
            Ok(viewed(&server, place, &block.session, env).await.is_some())
        })
    }
}

impl Demos for Rex {
    fn start_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(start_demo(demo))
    }

    fn demo_screen<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { Server::recorded(&place.data)?.capture(place.id()).await })
    }
}

impl Types for Rex {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Server::recorded(&place.data)?.send(place.id(), keys).await })
    }
}

pub(super) fn options(config: &crate::config::Rex) -> super::Options {
    super::Options {
        enabled: config.enabled,
        opens_places: config.new_window,
        opens_splits: config.placement == Placement::Split,
        name_template: config.window_name.clone(),
        group_template: Some(config.session_name.clone()),
        close_when_done: config.close_when_done,
        nested_zmx: config.nested_zmx,
    }
}

fn in_rex(env: &Environment) -> bool {
    env.nonempty("REX_BLOCK").is_some()
}

/// The block the process that inherited `env` runs in, with how to reach
/// its server. Rex names the block alone, which keeps its ID when it moves
/// to another session, so a block's origin names no session: Shoal reads it
/// from the block.
fn origin(env: &Environment) -> Option<Origin> {
    let block = env.nonempty("REX_BLOCK")?;
    let server = Server::here(env).ok()?;
    Some(Origin {
        host: HostName::Rex,
        group: None,
        place: Some(block.to_owned()),
        data: server.data(),
        owned: false,
        instance: None,
        nested: None,
    })
}

async fn reveal(
    server: &Server,
    block: &Block,
    place: &Origin,
    name: &str,
    env: &Environment,
) -> Result<()> {
    server.focus(&block.session, place.id()).await?;
    if Rex.same_server(place, env) {
        return Ok(());
    }
    if server.show_in_app(block).await? {
        shoal_core::outln!("Opened {name} in the Rex app");
    } else {
        shoal_core::outln!("Opened {name} in a Rex window; open Rex to see it");
    }
    Ok(())
}

/// Bring `place`, `name`'s block, before a user on another machine. A
/// block of Shoal's own server shows in the terminal Shoal made here for
/// them. Another block comes forward in their Rex app, which connects to
/// this machine's server as a client of its own: refused where that user has
/// no Rex app, or one that does not connect here, naming the address to add.
async fn reveal_elsewhere(place: &Origin, name: &str, viewer: &Elsewhere<'_>) -> Result<()> {
    let server = Server::recorded(&place.data)?;
    if let Some(socket) = server.managed_socket() {
        return viewer::show_here(socket, place.id(), name).await;
    }
    let machine = viewer.machine;
    let Some(label) = viewer.app else {
        bail!(
            "{name} runs in a Rex block on machine {machine}; open Rex on your machine, connected to that machine's Rex, to see it"
        );
    };
    let block = (server.block(place.id()).await?).context("the Rex block is gone")?;
    server.focus(&block.session, place.id()).await?;
    if server.show_in_app_labelled(label, &block).await? {
        shoal_core::outln!("Opened {name} in the Rex app on {label}");
        return Ok(());
    }
    match server.address().await? {
        Some(address) => bail!(
            "the Rex app on {label} is not connected to machine {machine}'s Rex; add {address} in Rex, then attach again"
        ),
        None => bail!(
            "the Rex app on {label} is not connected to machine {machine}'s Rex, which serves no address other machines reach; set up Tailscale in Rex on {machine}"
        ),
    }
}

/// The socket of Shoal's own server, whose block at `place` shows in the
/// terminal of the process that inherited `env`, unless that terminal is a
/// block of the same session, `session`, where the window comes forward
/// instead. Another server's block shows in the Rex app.
async fn viewed<'a>(
    server: &'a Server,
    place: &Origin,
    session: &str,
    env: &Environment,
) -> Option<&'a Path> {
    let socket = server.managed_socket()?;
    let caller = origin(env).filter(|_| Rex.same_server(place, env));
    let Some(caller) = caller else {
        return Some(socket);
    };
    match server.block(caller.id()).await {
        Ok(Some(own)) if own.session == session => None,
        _ => Some(socket),
    }
}

/// Type `argv` into the block of `place` once its shell is back at its
/// prompt. A block whose `rex` is gone, as after Rex was uninstalled, is
/// not, so a restore falls back to another place.
async fn run_at_prompt(
    state: &Path,
    place: &Origin,
    argv: &[OsString],
    env: &[(&str, String)],
) -> Result<bool> {
    let Ok(server) = Server::recorded(&place.data) else {
        return Ok(false);
    };
    if !server.at_prompt(place.id()).await {
        return Ok(false);
    }
    let typed = Typed::new(state, argv, env)?;
    server.send(place.id(), typed.text()).await?;
    typed.hand_over()?;
    Ok(true)
}

async fn session_at(place: &Origin) -> Result<Option<Session>> {
    let server = Server::recorded(&place.data)?;
    let Some(block) = server.block(place.id()).await? else {
        return Ok(None);
    };
    let name = server.name(place.id(), &block).await?;
    let name = name.unwrap_or_else(|| place.id().to_owned());
    let clients = server.showing(&block.session).await?;
    Ok(Some(Session::open(name, clients, place)))
}

async fn rename_block(place: &Origin, expected: Option<&str>, label: &str) -> Result<()> {
    let server = Server::recorded(&place.data)?;
    let Some(block) = server.block(place.id()).await? else {
        return Ok(());
    };
    if let Some(expected) = expected
        && server.name(place.id(), &block).await?.as_deref() != Some(expected)
    {
        return Ok(());
    }
    server.rename(place.id(), &block, label).await
}

#[cfg(test)]
mod tests;
