//! The starts the daemon runs later for a terminal that queued them.
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use super::groups;
use crate::{
    agents::HomeRecords,
    caller::Caller,
    config::Effective,
    model::{Repository, Space, Workspace},
    sessions::Origin,
    terminal::place_plan::{PlacePlan, open_place},
    terminal::{
        Beside, Configured, GroupSpace, Places, chat_place_env, open_in_background, place_env,
        queued::{NO_QUEUED_HOST, queued_origin},
        shoal_command,
    },
};
use shoal_protocol::space_names::SpaceSelector;

/// Start an admitted queue entry's `plan` in `space`, in the background
/// where the terminal that queued it would have, returning the place.
pub async fn start_place(
    caller: Caller<'_>,
    settings: &Effective,
    plan: &mut PlacePlan,
    space: &Space,
) -> Result<Origin> {
    let paths = caller.paths;
    let origin = queued_origin(caller.env)?;
    let repo = groups::Repo::of_space(space);
    let group = GroupSpace {
        id: &space.id,
        name: &space.name,
    };
    groups::first_queued(
        caller,
        settings,
        origin.as_ref(),
        (group, &repo),
        space.workdir.path(),
        async |host, group| {
            let Some(places) = host.places() else {
                return Ok(None);
            };
            let template = host.options.name_template.clone();
            super::naming::name_plan(paths, template, plan, space).await?;
            let beside = Beside::opening(group);
            open_place(
                (paths, caller.env),
                host,
                places,
                beside,
                plan,
                space,
                false,
            )
            .await
            .map(Some)
        },
    )
    .await?
    .context(NO_QUEUED_HOST)
}

/// Run Shoal with `args`, which restore an agent of `workspace`, for the
/// daemon's worker, which has no terminal: in the background of the first
/// place a queued start from there can open.
pub async fn restore_in_background(
    caller: Caller<'_>,
    settings: &Effective,
    workspace: &Workspace,
    args: &[OsString],
) -> Result<()> {
    let origin = queued_origin(caller.env)?;
    let repo = groups::Repo::Id(workspace.repository_id().as_str());
    let group = GroupSpace {
        id: &workspace.id,
        name: &workspace.name,
    };
    groups::first_queued(
        caller,
        settings,
        origin.as_ref(),
        (group, &repo),
        &workspace.path,
        async |host, group| {
            let Some(places) = host.places() else {
                return Ok(None);
            };
            start_in_background(
                caller,
                host,
                places,
                Beside::opening(group),
                workspace,
                args,
            )
            .await
            .map(Some)
        },
    )
    .await?
    .context(NO_QUEUED_HOST)
}

/// Run Shoal's `argv` for the chat `space` of `repository`, or of none, in
/// `cwd`, its checkout, worktree or `root_dir`. It runs in a new background
/// place of the first host that would start a queued agent, for the user to
/// attach to. A `restore` records the place as the chat's, as a
/// workspace's restore does. Returns how that host reports it.
pub async fn start_chat(
    caller: Caller<'_>,
    settings: &Effective,
    repository: Option<&Repository>,
    cwd: &Path,
    space: GroupSpace<'_>,
    argv: Vec<OsString>,
    restore: bool,
) -> Result<String> {
    let paths = caller.paths;
    let name = space.name;
    let origin = queued_origin(caller.env)?;
    let repo = groups::Repo::of_chat(repository, cwd);
    groups::first_queued(
        caller,
        settings,
        origin.as_ref(),
        (space, &repo),
        cwd,
        async |host, group| {
            let Some(places) = host.places() else {
                return Ok(None);
            };
            let beside = Beside::opening(group);
            let mut argv = argv.clone();
            if restore {
                let host_name = host.host.name().as_str();
                argv.extend(["--opened-in".into(), host_name.into()]);
                if host.closes_when_done {
                    argv.extend(["--close-in".into(), host_name.into()]);
                }
            }
            let env = chat_place_env(paths, caller.env)?;
            let process = (&**paths, caller.env);
            open_in_background(process, places, beside, (cwd, name), &argv, &env).await?;
            Ok(Some(format!(
                "Started {name} {}",
                places.background_place(name)
            )))
        },
    )
    .await?
    .context(NO_QUEUED_HOST)
}

/// Run Shoal with `args`, a restore of the agent of the chat `space`, in
/// its home. It runs in a new background place of the first host that
/// would start a queued agent.
pub async fn restore_chat(
    caller: Caller<'_>,
    settings: &Effective,
    space: &Space,
    args: &[OsString],
) -> Result<()> {
    let paths = caller.paths;
    let records = crate::homes::records(paths, &SpaceSelector::id(&space.id)).await?;
    let home = records.home()?;
    let repository = match &records {
        HomeRecords::Chat { repository, .. } => repository.as_ref(),
        HomeRecords::Workspace(_) => None,
    };
    let group = GroupSpace {
        id: &space.id,
        name: &space.name,
    };
    let argv = shoal_command(paths, args)?;
    start_chat(caller, settings, repository, home.path(), group, argv, true).await?;
    Ok(())
}

/// Run Shoal with `args`, a restore of `workspace`, in a new background
/// place of `host`'s `places` `beside`. The restore closes the place with
/// the workspace when config says so.
pub async fn start_in_background(
    caller: Caller<'_>,
    host: &Configured,
    places: &dyn Places,
    beside: Beside<'_>,
    workspace: &Workspace,
    args: &[OsString],
) -> Result<()> {
    let paths = caller.paths;
    let template = host.options.name_template.clone();
    let label = super::naming::workspace_label(paths, template, host.host, workspace).await;
    let name = host.host.name().as_str();
    // The restore records its place before anything can run there.
    let mut argv = shoal_command(paths, args)?;
    argv.extend(["--opened-in".into(), name.into()]);
    if host.closes_when_done {
        argv.extend(["--close-in".into(), name.into()]);
    }
    let env = place_env(paths, caller.env)?;
    let process = (&**paths, caller.env);
    let at = (workspace.path.as_path(), label.as_str());
    open_in_background(process, places, beside, at, &argv, &env).await
}
