use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use std::path::Path;

use anyhow::{Context as _, Result};

use super::{
    Caller,
    here::{created_here, label_current, place_here, record_owned},
};
use crate::{
    env,
    sessions::HostName,
    terminal::{Host, Owner, Places, named},
};

/// The place hosts the space in place of the caller's shell.
pub struct Place {
    host: &'static dyn Host,
    id: String,
    closes_when_done: bool,
    focused: bool,
}

impl Place {
    pub fn here(
        host: HostName,
        (closes_when_done, focused): (bool, bool),
        env: &crate::env::Environment,
    ) -> Result<Self> {
        let host = named(host);
        let id = place_here(host, env).with_context(|| {
            format!("{} did not name the place this worker runs in", host.name())
        })?;
        Ok(Self {
            host,
            id,
            closes_when_done,
            focused,
        })
    }
}

/// Once opened focused, the place is where `attach -` returns. A session the
/// user opened is labelled once an agent starts in it.
pub async fn host_space(
    caller: Caller<'_>,
    owner: Owner<'_>,
    runs_agent: bool,
    label: &str,
) -> Result<()> {
    match (caller.place, runs_agent) {
        // A place is labelled before it is watched, since the watcher only
        // closes a place it finds hosting the workspace.
        (Some(place), _) => {
            if let Some(sessions) = place.host.sessions() {
                let state = &caller.paths.state;
                sessions.label_current(state, owner, caller.env).await?;
            }
            label_place(caller, place.host, owner.id(), label).await;
            if place.closes_when_done
                && let Owner::Workspace(workspace) = owner
            {
                crate::watchers::start_watcher(caller, place.host, &place.id, workspace).await?;
            }
            if place.focused {
                crate::history::record_attach(caller.paths, &SpaceSelector::id(owner.id())).await;
            }
            Ok(())
        }
        (None, true) => label_current(caller, owner).await,
        (None, false) => Ok(()),
    }
}

/// Neither the label nor the record is needed for the space to work, so a
/// failure only warns.
async fn label_place(caller: Caller<'_>, host: &dyn Host, space: &SpaceId, label: &str) {
    let Some(here) = created_here(host, caller.env).await else {
        return;
    };
    if let Some(places) = host.places()
        && let Err(error) = places.rename_place(&here, None, label).await
    {
        eprintln!("warning: cannot name the {} place: {error:#}", host.name());
    }
    record_owned(caller, space, here).await;
}

/// The caller's own shell, or that of the place opened for it.
pub fn follows_caller(caller: Caller<'_>) -> bool {
    caller
        .place
        .as_ref()
        .is_none_or(|place| place.host.places().is_none_or(Places::places_keep_shells))
}

/// The place stays open while the shell runs. The caller's own terminal gets
/// its shell back instead.
pub async fn open_shell(caller: Caller<'_>, cwd: &Path) -> Result<i32> {
    if caller.place.is_none() {
        return Ok(0);
    }
    let shell = (caller.env.var_os("SHELL"))
        .filter(|shell| !shell.is_empty())
        .unwrap_or("/bin/sh".as_ref());
    let mut shell = tokio::process::Command::new(shell);
    env::hand_down(shell.as_std_mut());
    let status = (shell.arg("-i").current_dir(cwd))
        .env_remove(env::SHELL_DIRECTIVE)
        .status()
        .await
        .context("open workspace shell")?;
    let code = shoal_core::execution::exit_code(status);
    Ok(caller.launch.session_exit_code(code))
}
