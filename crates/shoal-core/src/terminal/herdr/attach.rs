//! Reaching the tab of a recorded pane: `shoal attach` finds it while the
//! pane is open, and showing it focuses the tab and, from a terminal outside
//! Herdr, attaches a Herdr client to the tab's session.
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::{Pane, TabInfo, TabState, herdr};
use crate::{
    env::Environment,
    sessions::{Origin, herdr::SERVER_VARS},
    subprocess::Run,
    terminal::Session,
};

/// The session at `place`, named after its tab, while its pane is open.
/// Herdr does not count its clients, so the session has one while its tab
/// is the focused one, which a connected client shows.
pub(super) async fn session_at(place: &Origin) -> Result<Option<Session>> {
    let Some(pane) = pane(place).await? else {
        return Ok(None);
    };
    let tab = tab(place, &pane.tab_id).await?;
    let label = tab.label.filter(|label| !label.is_empty());
    let name = label.unwrap_or(pane.tab_id);
    Ok(Some(Session::open(name, u32::from(tab.focused), place)))
}

/// Focus the tab of the pane at `place`, attaching the terminal of the
/// process that inherited `env` to the tab's Herdr session when it runs
/// outside Herdr.
pub(super) async fn reveal(place: &Origin, env: &Environment) -> Result<()> {
    let client = client_session(place, |name| env.var(name).map(ToOwned::to_owned))?;
    let pane = pane(place).await?.context("the Herdr pane is gone")?;
    focus_tab(place, &pane.tab_id).await?;
    match client {
        Some(session) => attach_client(place, &session.name(place).await?, env).await,
        None => Ok(()),
    }
}

/// The Herdr session holding a server, as a record of the server's
/// variables names it.
#[derive(Debug, PartialEq, Eq)]
enum HerdrSession<'a> {
    Named(&'a str),
    /// The session whose server listens on this socket.
    AtSocket(&'a str),
    /// Herdr's default session, which a record of no variables reaches.
    Default,
}

impl HerdrSession<'_> {
    /// The session's name, from the list of sessions of the `herdr` that
    /// reaches `place` unless the record names it.
    async fn name(&self, place: &Origin) -> Result<String> {
        if let Self::Named(name) = self {
            return Ok((*name).to_owned());
        }
        self.find(&listed_sessions(place).await?)
            .map(|session| session.name.clone())
            .context("Herdr lists no session holding the tab; open it in Herdr")
    }

    /// The one of `sessions` this is.
    fn find<'a>(&self, sessions: &'a [ListedSession]) -> Option<&'a ListedSession> {
        sessions.iter().find(|session| match self {
            Self::Named(name) => session.name == *name,
            Self::AtSocket(socket) => session.socket_path.as_deref() == Some(*socket),
            Self::Default => session.default,
        })
    }
}

async fn listed_sessions(place: &Origin) -> Result<Vec<ListedSession>> {
    let mut list = herdr(place);
    list.args(["session", "list", "--json"]);
    let output = Run::new(list)
        .checked()
        .await
        .context("list Herdr sessions")?;
    let listed: Sessions =
        serde_json::from_slice(&output.stdout).context("invalid Herdr session list")?;
    Ok(listed.sessions)
}

#[derive(Deserialize)]
struct Sessions {
    sessions: Vec<ListedSession>,
}
#[derive(Deserialize)]
struct ListedSession {
    name: String,
    #[serde(default)]
    default: bool,
    socket_path: Option<String>,
}

/// The Herdr session a terminal with the variables `current` gives attaches
/// to show `place`, or `None` when it already shows it, as a pane of the
/// same server does.
fn client_session(
    place: &Origin,
    current: impl Fn(&str) -> Option<String>,
) -> Result<Option<HerdrSession<'_>>> {
    let session = place.data.get("HERDR_SESSION").map(String::as_str);
    if current("HERDR_ENV").as_deref() != Some("1") {
        let socket = place.data.get("HERDR_SOCKET_PATH").map(String::as_str);
        // The socket routes before the session name, as `herdr` reads them.
        return Ok(Some(match (socket, session) {
            (Some(socket), _) => HerdrSession::AtSocket(socket),
            (None, Some(session)) => HerdrSession::Named(session),
            (None, None) => HerdrSession::Default,
        }));
    }
    if same_server(&place.data, current) {
        return Ok(None);
    }
    match session {
        Some(session) => bail!(
            "the Herdr tab runs in Herdr session {session}; open it there or attach from outside Herdr"
        ),
        None => bail!("the Herdr tab runs in another Herdr session; open it there"),
    }
}

/// Whether `current` names the server `recorded` does, by the first
/// variable both have. A pane that recorded none shares the current server;
/// one that recorded a variable the current process lacks does not.
fn same_server(
    recorded: &BTreeMap<String, String>,
    current: impl Fn(&str) -> Option<String>,
) -> bool {
    match SERVER_VARS
        .iter()
        .find_map(|name| Some((recorded.get(*name)?, current(name)?)))
    {
        Some((recorded, current)) => *recorded == current,
        None => !SERVER_VARS.iter().any(|name| recorded.contains_key(*name)),
    }
}

/// The pane at `place`, or `None` when Herdr reports it gone.
async fn pane(place: &Origin) -> Result<Option<Pane>> {
    super::pane(herdr(place), place.id()).await
}

async fn tab(place: &Origin, tab: &str) -> Result<TabState> {
    let mut get = herdr(place);
    get.args(["tab", "get", tab]);
    let output = Run::new(get).checked().await.context("query Herdr tab")?;
    let info: TabInfo =
        serde_json::from_slice(&output.stdout).context("invalid Herdr tab response")?;
    Ok(info.result.tab)
}

async fn focus_tab(place: &Origin, tab: &str) -> Result<()> {
    let mut focus = herdr(place);
    focus.args(["tab", "focus", tab]);
    Run::new(focus)
        .checked()
        .await
        .context("focus the Herdr tab")?;
    Ok(())
}

/// Attach the terminal of this process, which inherited `env`, to Herdr
/// `session`, through the `herdr` that reaches `place`, until the user
/// detaches.
async fn attach_client(place: &Origin, session: &str, env: &Environment) -> Result<()> {
    let status = herdr(place)
        .args(["session", "attach", session])
        .status()
        .await
        .context("run herdr")?;
    crate::execution::reset_input_modes(env);
    if !status.success() {
        bail!("herdr exited with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
