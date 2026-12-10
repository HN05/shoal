//! The place this process runs in.
use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;

use super::Caller;
use crate::{
    env::Environment,
    sessions::{HostName, Origin},
    terminal::{Host, Owner, current_place, hosts, named, origin_here, with_instance},
};

/// Whether the place this process runs in closes once the space `space` is
/// removed, ending anything it streams: a watcher closes it then, or the
/// daemon does, which records it as a place Shoal created for the space or
/// whose host labels it as the space's session. A space of another joined
/// machine owns no place of this one.
pub async fn closes_with(caller: Caller<'_>, space: &SpaceId) -> Result<bool> {
    let paths = caller.paths;
    if crate::watchers::closes_with(caller, space).await {
        return Ok(true);
    }
    let Some(place) = current_place(caller.env).await else {
        return Ok(false);
    };
    let selector = SpaceSelector::id(space);
    if crate::client::spaces::present_space(paths, &selector, Question::Control)
        .await?
        .is_none()
    {
        return Ok(false);
    }
    Ok(
        crate::client::places::place_ownership(paths, space, &place).await?
            == crate::sessions::PlaceOwnership::Space,
    )
}

/// Record `place`, one Shoal created for `space`, a workspace or a chat,
/// so the daemon closes it once the space is removed. Without the record
/// the place stays open, so a failure only warns.
pub(super) async fn record_owned(caller: Caller<'_>, space: &SpaceId, place: Origin) {
    if let Err(error) = crate::client::places::record_owned_place(caller.paths, space, place).await
    {
        eprintln!("warning: cannot record the place Shoal opened: {error:#}");
    }
}

/// Record the place this process runs in, one the host named `host`
/// created for `space`, as [`record_owned`] does.
pub async fn record_owned_here(caller: Caller<'_>, host: HostName, space: &SpaceId) {
    if let Some(place) = created_here(named(host), caller.env).await {
        record_owned(caller, space, place).await;
    }
}

/// The place of `host` this process, which inherited `env`, runs in, one
/// `host` created, with what tells it apart from a later place under its
/// ID. Only that host names it: another host's variables this process
/// inherited name a place Shoal did not create. Without what tells it
/// apart, a record of the place could name a later one, so a failure only
/// warns.
pub(super) async fn created_here(host: &dyn Host, env: &Environment) -> Option<Origin> {
    let place = origin_here(host, env)?;
    match with_instance(host, place, env).await {
        Ok(place) => Some(place),
        Err(error) => {
            eprintln!("warning: cannot record the place Shoal opened: {error:#}");
            None
        }
    }
}

/// Close the place of the host named `host` that this process runs in once
/// `workspace` is done. Without a watcher the place stays open, so a
/// failure only warns.
pub async fn close_here_when_done(caller: Caller<'_>, host: HostName, workspace: &SpaceId) {
    if let Err(error) = watch_here(caller, host, workspace, false).await {
        eprintln!("warning: {error:#}");
    }
}

/// Close the place of the host named `host` that this process runs in, one
/// opened in the background for `workspace` before anything labelled it,
/// once the workspace is done. The place is labelled with the workspace
/// first, since the watcher only closes a place it finds hosting it; the
/// agent that starts there adds its own name.
pub async fn close_background_place_when_done(
    caller: Caller<'_>,
    host: HostName,
    workspace: &SpaceId,
) {
    if let Err(error) = watch_here(caller, host, workspace, true).await {
        eprintln!("warning: {error:#}");
    }
}

/// Watch the place of the host named `host` that this process runs in,
/// labelling it with `workspace` first when `label`.
async fn watch_here(
    caller: Caller<'_>,
    host: HostName,
    workspace: &SpaceId,
    label: bool,
) -> Result<()> {
    let host = named(host);
    let place = place_here(host, caller.env)
        .with_context(|| format!("{} did not name the place this agent runs in", host.name()))?;
    if label && let Some(sessions) = host.sessions() {
        let owner = Owner::Workspace(workspace);
        sessions
            .label_current(&caller.paths.state, owner, caller.env)
            .await?;
    }
    crate::watchers::start_watcher(caller, host, &place, workspace).await
}

/// The ID of the place of `host` the process that inherited `env` runs in,
/// from its origin record.
pub(super) fn place_here(host: &dyn Host, env: &Environment) -> Option<String> {
    origin_here(host, env).and_then(|origin| origin.place)
}

/// Mark the session this process runs in, when it runs in one, as
/// `owner`'s, so cleanup closes it with `owner`.
pub async fn label_current(caller: Caller<'_>, owner: Owner<'_>) -> Result<()> {
    for host in hosts().filter_map(Host::sessions) {
        host.label_current(&caller.paths.state, owner, caller.env)
            .await?;
    }
    Ok(())
}
