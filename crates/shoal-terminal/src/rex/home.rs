//! Shells in spaces' worktrees that the user opens from Home, the user's
//! session on Shoal's dedicated server. The record of such a shell marks it
//! in its data, so a later open finds it among the space's places, wherever
//! the user moved it.
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

use super::{HostName, Origin, Server, groups::home_session};
use crate::{HomeOpening, HomeShell, OpenedShell, sessions::rex::Shell};

const HOME_SHELL: &str = "home_shell";

/// Open `shell` on `server`, the dedicated server of `state`: the space's
/// shell that still runs, when `shell` reuses one, else a new block.
pub(super) async fn open_shell(
    state: &Path,
    server: &Server,
    shell: HomeShell<'_>,
) -> Result<OpenedShell> {
    if matches!(shell.opening, HomeOpening::Reuse)
        && let Some(place) = running_shell(state, server, shell.recorded).await?
    {
        return Ok(OpenedShell {
            place,
            created: false,
        });
    }
    let (session, beside) = match shell.opening {
        HomeOpening::Split(caller) => (
            caller_session(state, server, caller).await?,
            Some(caller.id()),
        ),
        HomeOpening::Reuse | HomeOpening::Window => (home_session(state, server).await?, None),
    };
    let opened = server
        .open(&Shell {
            session: &session,
            label: shell.space.name,
            cwd: shell.cwd,
            focus: true,
            command: None,
            beside,
        })
        .await?;
    Ok(OpenedShell {
        place: shell_place(server, opened.block),
        created: true,
    })
}

/// The first of `recorded` that is a Home shell of `state`'s server whose
/// block still runs.
async fn running_shell(
    state: &Path,
    server: &Server,
    recorded: &[Origin],
) -> Result<Option<Origin>> {
    let shells = recorded.iter().filter(|place| {
        place.host == HostName::Rex
            && is_home_shell(place)
            && Server::managed_state(&place.data) == Some(state)
    });
    for shell in shells {
        if server.block(shell.id()).await?.is_some() {
            return Ok(Some(shell_place(server, shell.id().to_owned())));
        }
    }
    Ok(None)
}

/// The session of `caller`'s block, which a split goes beside: a block of
/// the same server.
async fn caller_session(state: &Path, server: &Server, caller: &Origin) -> Result<String> {
    ensure!(
        caller.host == HostName::Rex && Server::managed_state(&caller.data) == Some(state),
        "a split opens beside a block of Shoal's Rex server; run it in one, or leave out --split"
    );
    let block = server.block(caller.id()).await?;
    Ok(block.context("the Rex block to split is gone")?.session)
}

pub(super) fn is_home_shell(place: &Origin) -> bool {
    place.data.contains_key(HOME_SHELL)
}

fn shell_place(server: &Server, block: String) -> Origin {
    let mut data = server.data();
    data.insert(HOME_SHELL.to_owned(), String::new());
    Origin {
        host: HostName::Rex,
        group: None,
        place: Some(block),
        data,
        owned: true,
        instance: None,
        nested: None,
    }
}

#[cfg(test)]
mod tests;
