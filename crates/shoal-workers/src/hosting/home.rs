//! Home is the user's session on Shoal's dedicated Rex server.
use anyhow::{Context as _, Result};
use shoal_protocol::{protocol::ConfigTarget, space_names::SpaceSelector};

use super::{Caller, here::record_owned};
use crate::{
    model::Workspace,
    sessions::Origin,
    terminal::{Configured, GroupSpace, HomeOpening, HomeShell, current_origin, named},
};

const NO_HOME: &str = "Home is a session of Shoal's Rex server; set terminal.default_host = \"rex\" to open worktrees there";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Reuses the workspace's shell in Home, else opens a new window there.
    Reuse,
    Window,
    /// A split beside the caller's block.
    Split,
}

/// A new shell is recorded as the workspace's, so its removal closes it.
pub async fn open_from_home(
    caller: Caller<'_>,
    workspace: &Workspace,
    opening: Opening,
) -> Result<()> {
    let space = SpaceSelector::id(&workspace.id);
    let target = ConfigTarget::Space(space.clone());
    let settings = crate::settings::of(caller.paths, target).await?;
    let recorded = crate::client::places::places(caller.paths, space)
        .await?
        .places;
    let here = current_origin(caller.env);
    let opening = home_opening(opening, here.as_ref())?;
    let shell = HomeShell {
        space: GroupSpace {
            id: &workspace.id,
            name: &workspace.name,
        },
        cwd: &workspace.path,
        opening,
        recorded: &recorded,
    };
    let state = &caller.paths.state;
    let opened = Configured::open_home_shell(&settings, state, shell, caller.env, caller.http);
    let opened = opened.await?.context(NO_HOME)?;
    if opened.created {
        record_owned(caller, &workspace.id, opened.place.clone()).await;
    }
    let places = (named(opened.place.host).places()).context("Rex shows no places")?;
    places
        .show(&opened.place, &workspace.name, caller.env)
        .await
}

fn home_opening(opening: Opening, here: Option<&Origin>) -> Result<HomeOpening<'_>> {
    Ok(match opening {
        Opening::Reuse => HomeOpening::Reuse,
        Opening::Window => HomeOpening::Window,
        Opening::Split => HomeOpening::Split(here.context(
            "--split opens beside the block this command runs in; run it in a block of Shoal's Rex server",
        )?),
    })
}
