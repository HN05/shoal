//! The tab holding a Herdr place. A place is a pane, while Herdr closes and
//! renames tabs; a watcher of an earlier release names the tab itself. These
//! reach the server this process runs under, as the watcher it serves does,
//! except a rename, which reaches the server its place records.
use anyhow::{Context as _, Result};
use tokio::process::Command;

use super::{AgentStatus, TabInfo, pane, query};
use crate::{
    env::Environment,
    sessions::{Origin, herdr},
    subprocess::Run,
    terminal::PlaceState,
};

/// The tab holding a place, with the agent status Herdr shows for the place.
struct Holding {
    tab: String,
    status: AgentStatus,
}

/// The tab holding `place`, or `None` once Herdr reports the place gone, on
/// the server the process that inherited `env` runs under.
async fn holding(place: &str, env: &Environment) -> Result<Option<Holding>> {
    if let Some(pane) = pane(here(env), place).await? {
        return Ok(Some(Holding {
            tab: pane.tab_id,
            status: pane.agent_status,
        }));
    }
    let tab = query::<TabInfo>(here(env), "tab", place).await?;
    Ok(tab.map(|info| Holding {
        tab: place.to_owned(),
        status: info.result.tab.agent_status,
    }))
}

/// Whether `place` is open, with its agent's turn as Herdr shows it.
pub(super) async fn state(place: &str, env: &Environment) -> Result<PlaceState> {
    Ok(match holding(place, env).await? {
        Some(holding) => PlaceState::Open(holding.status.turn()),
        None => PlaceState::Gone,
    })
}

/// Whether `place` and `here` are in one tab, so closing the tab of `place`
/// ends `here`. A place that is gone has no tab left to close; a failed query
/// proves nothing, so it counts as one tab.
pub(super) async fn shared(place: &str, here: &str, env: &Environment) -> bool {
    if place == here {
        return true;
    }
    match (holding(place, env).await, holding(here, env).await) {
        (Ok(Some(place)), Ok(Some(here))) => place.tab == here.tab,
        (Ok(None), _) | (_, Ok(None)) => false,
        _ => true,
    }
}

/// Close the tab holding `place`; a place that is gone leaves nothing to
/// close.
pub(super) async fn close(place: &str, env: &Environment) -> Result<()> {
    let Some(holding) = holding(place, env).await? else {
        return Ok(());
    };
    run_on(here(env), ["tab", "close", &holding.tab])
        .await
        .with_context(|| format!("cannot close Herdr tab {}", holding.tab))
}

/// Name the tab holding `place` `label`, on the server `place` records,
/// and, with `expected`, only while it shows that; a place that is gone
/// leaves nothing to rename.
pub(super) async fn rename(place: &Origin, expected: Option<&str>, label: &str) -> Result<()> {
    let Some(pane) = pane(super::herdr(place), place.id()).await? else {
        return Ok(());
    };
    if let Some(expected) = expected
        && label_of(place, &pane.tab_id).await?.as_deref() != Some(expected)
    {
        return Ok(());
    }
    rename_tab(place, &pane.tab_id, label).await
}

/// The label `tab`, on the server `place` records, shows; `None` once it
/// is gone.
async fn label_of(place: &Origin, tab: &str) -> Result<Option<String>> {
    let tab = query::<TabInfo>(super::herdr(place), "tab", tab).await?;
    Ok(tab.and_then(|tab| tab.result.tab.label))
}

async fn rename_tab(place: &Origin, tab: &str, label: &str) -> Result<()> {
    run_on(super::herdr(place), ["tab", "rename", tab, label])
        .await
        .with_context(|| format!("cannot rename Herdr tab {tab}"))
}

async fn run_on<const N: usize>(mut command: Command, args: [&str; N]) -> Result<()> {
    command.args(args);
    Run::new(command).checked().await?;
    Ok(())
}

/// A `herdr` command reaching the server the process that inherited `env`
/// runs under, through the `herdr` its variables name.
fn here(env: &Environment) -> Command {
    herdr::command(&super::workspaces::server_here(env))
}
