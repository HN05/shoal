//! The Zellij CLI against the sessions of one socket directory. Zellij
//! numbers a session's panes afresh each time its server starts, so a pane
//! under a recorded ID is the recorded one only on the server instance that
//! created it, which Shoal reads just before each command on such a pane.
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use futures_util::future::BoxFuture;
use serde::Deserialize;
use tokio::process::Command;

use crate::{
    env::{self, Environment},
    process::identity::details::{self, CommandLine},
    subprocess::Run,
    tools::Tool,
};

const SOCKET_DIR: &str = "socket_dir";
const LAYOUT_PLUGINS: &[&str] = &["tab-bar", "status-bar", "compact-bar"];
/// The oldest Zellij Shoal supports, the first that opens tabs and panes
/// without focusing them.
const OLDEST: (u32, u32) = (0, 45);
/// The longest name Shoal gives a session, whose socket path is short on
/// macOS; the session's tab shows the whole label.
const MAX_SESSION_LEN: usize = 20;
/// The longest socket path macOS takes, and what Zellij puts between the
/// socket directory and the session's name.
const MAX_SOCKET_PATH: usize = 103;
const CONTRACT_DIR: &str = "/contract_version_1/";
/// Only a hang guard: Zellij lists what Shoal did soon after it answers, though
/// a loaded machine can take seconds.
const PANE_POLL: Duration = Duration::from_millis(100);
const PANE_WAIT: Duration = Duration::from_secs(30);
/// Only a hang guard: Zellij finds the session once its server answers in time.
const UNANSWERED_RETRY: Duration = Duration::from_millis(100);
const UNANSWERED_ATTEMPTS: u32 = 100;
/// Under load Zellij can list none of the clients that show a session. Few
/// enough that a session no client shows costs no noticeable wait.
const CLIENTLESS_ASKS: u32 = 3;

const TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) const SOCKET_DIR_VAR: &str = "ZELLIJ_SOCKET_DIR";
pub(crate) const SESSION_VAR: &str = "ZELLIJ_SESSION_NAME";
pub(crate) const PANE_VAR: &str = "ZELLIJ_PANE_ID";
/// The variables Zellij sets in each pane, which name its place and keep a
/// client from starting inside it.
pub(crate) const PLACE_VARS: &[&str] = &["ZELLIJ", SESSION_VAR, PANE_VAR];
pub(crate) const SERVER_VARS: &[&str] = &[SOCKET_DIR_VAR];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Zellij {
    socket_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaneRef<'a> {
    pub(crate) session: &'a str,
    pub(crate) pane: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pane {
    pub(crate) id: String,
    pub(crate) tab: u64,
    pub(crate) tab_name: String,
    pub(crate) command: Option<String>,
    /// Whether its command exited and Zellij holds the pane open.
    pub(crate) exited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    pub(crate) session: String,
    pub(crate) pane: String,
    pub(crate) instance: String,
    pub(crate) socket_dir: PathBuf,
}

pub(crate) struct Shell<'a> {
    pub(crate) label: &'a str,
    pub(crate) cwd: &'a Path,
    pub(crate) focus: bool,
    pub(crate) command: &'a [String],
    pub(crate) env: &'a Environment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Server {
    pid: u32,
    parent: u32,
    socket_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listening {
    server: Server,
    socket: OsString,
}

#[derive(Deserialize)]
struct Listed {
    id: u64,
    is_plugin: bool,
    #[serde(default)]
    is_suppressed: bool,
    #[serde(default)]
    plugin_url: Option<String>,
    tab_id: u64,
    #[serde(default)]
    tab_name: String,
    #[serde(default)]
    exited: bool,
    #[serde(default)]
    pane_command: Option<String>,
}

impl Pane {
    pub(crate) fn is_terminal(&self) -> bool {
        self.id.starts_with("terminal_")
    }
}

impl Zellij {
    pub(crate) fn recorded(data: &BTreeMap<String, String>) -> Self {
        Self {
            socket_dir: data.get(SOCKET_DIR).map(PathBuf::from),
        }
    }

    pub(crate) fn here(env: &Environment) -> Self {
        Self {
            socket_dir: env.nonempty(SOCKET_DIR_VAR).map(PathBuf::from),
        }
    }

    pub(crate) fn data(socket_dir: &Path) -> BTreeMap<String, String> {
        BTreeMap::from([(
            SOCKET_DIR.to_owned(),
            socket_dir.to_string_lossy().into_owned(),
        )])
    }

    /// Commands on a place recorded without a socket directory reach its server
    /// whatever this process's default directory.
    pub(crate) async fn reaching(self, session: &str) -> Result<Self> {
        if self.socket_dir.is_some() {
            return Ok(self);
        }
        Ok(match self.server(session).await? {
            Some(server) => Self {
                socket_dir: Some(server.socket_dir),
            },
            None => self,
        })
    }

    pub(crate) fn socket_dir(&self) -> Option<&Path> {
        self.socket_dir.as_deref()
    }

    pub(crate) fn same_sessions(&self, other: &Self) -> bool {
        match (&self.socket_dir, &other.socket_dir) {
            (Some(mine), Some(theirs)) => same_dir(mine, theirs),
            (mine, theirs) => mine == theirs,
        }
    }

    /// An empty socket directory, as a start queued from no terminal carries,
    /// is unset.
    fn command(&self) -> Command {
        let mut command = Command::new(Tool::Zellij.program());
        crate::env::hand_down(command.as_std_mut());
        command.stdin(std::process::Stdio::null());
        for name in PLACE_VARS.iter().chain(SERVER_VARS) {
            command.env_remove(name);
        }
        if let Some(dir) = self.socket_dir.as_deref() {
            command.env(SOCKET_DIR_VAR, dir);
        }
        command
    }

    fn action(&self, session: &str) -> Command {
        let mut command = self.command();
        command.args(["--session", session, "action"]);
        command
    }

    pub(crate) async fn ensure_supported(&self) -> Result<()> {
        let mut version = self.command();
        version.arg("--version");
        let version = run(version).await?;
        if let Some(found) = parse_version(&version) {
            ensure!(
                found >= OLDEST,
                "{} is too old; Shoal needs Zellij {}.{} or later",
                version.trim(),
                OLDEST.0,
                OLDEST.1
            );
        }
        Ok(())
    }

    pub(crate) async fn instance(&self, session: &str) -> Result<Option<(String, PathBuf)>> {
        let Some(server) = self.server(session).await? else {
            return Ok(None);
        };
        let Some(identity) = crate::process::identity::capture(server.pid)? else {
            return Ok(None);
        };
        Ok(Some((
            format!("{}:{}", identity.pid, identity.birth),
            server.socket_dir,
        )))
    }

    async fn server(&self, session: &str) -> Result<Option<Server>> {
        let (name, socket_dir) = (session.to_owned(), self.socket_dir.clone());
        let named = tokio::task::spawn_blocking(move || servers_of(&name, socket_dir.as_deref()))
            .await
            .context("process listing worker failed")??;
        let mut servers = without_forks(named).into_iter();
        let server = servers.next();
        ensure!(
            servers.next().is_none(),
            "several Zellij sessions are named {session}; set {SOCKET_DIR_VAR}"
        );
        Ok(server)
    }

    pub(crate) async fn panes(&self, session: &str) -> Result<Vec<Pane>> {
        self.panes_on(session, None).await
    }

    async fn panes_on(&self, session: &str, instance: Option<&str>) -> Result<Vec<Pane>> {
        let list = ["list-panes", "--all", "--json"];
        let listed = self
            .session_listing(session, instance, &list, lists_panes)
            .await?;
        parse_panes(&listed)
    }

    async fn session_listing(
        &self,
        session: &str,
        instance: Option<&str>,
        args: &[&str],
        answered: fn(&str) -> bool,
    ) -> Result<String> {
        let list = || {
            let mut list = self.action(session);
            list.args(args);
            list
        };
        let listed = self
            .answer(session, instance, list, answered)
            .await
            .with_context(|| format!("list Zellij session {session}"))?;
        Ok(listed.unwrap_or_default())
    }

    /// Zellij reports a busy session missing without sending the action, and
    /// under load a command can return before its answer or without knowing it,
    /// so Shoal asks again while the server still runs.
    async fn answer(
        &self,
        session: &str,
        instance: Option<&str>,
        list: impl Fn() -> Command,
        answered: fn(&str) -> bool,
    ) -> Result<Option<String>> {
        asked_while_running(
            || async { Ok(reply(list()).await?.listing(answered)) },
            || self.runs(session, instance),
        )
        .await
    }

    /// Zellij reports a busy session missing without sending the action, so
    /// Shoal sends it again while the server still runs, but never once Zellij
    /// sent it.
    async fn send(
        &self,
        session: &str,
        instance: Option<&str>,
        action: impl Fn() -> Command,
    ) -> Result<Option<Acted>> {
        asked_while_running(
            || async { Ok(reply(action()).await?.acted()) },
            || self.runs(session, instance),
        )
        .await
    }

    async fn act(
        &self,
        session: &str,
        instance: Option<&str>,
        action: impl Fn() -> Command,
    ) -> Result<Acted> {
        self.send(session, instance, action)
            .await?
            .with_context(|| format!("the Zellij session {session} ended"))
    }

    pub(crate) async fn pane(
        &self,
        place: PaneRef<'_>,
        instance: Option<&str>,
    ) -> Result<Option<Pane>> {
        if let Some(instance) = instance
            && !self.on_instance(place.session, instance).await?
        {
            return Ok(None);
        }
        Ok(self
            .panes_on(place.session, instance)
            .await?
            .into_iter()
            .find(|pane| pane.id == place.pane))
    }

    async fn runs(&self, session: &str, instance: Option<&str>) -> Result<bool> {
        match instance {
            Some(instance) => self.on_instance(session, instance).await,
            None => Ok(self.server(session).await?.is_some()),
        }
    }

    async fn on_instance(&self, session: &str, instance: &str) -> Result<bool> {
        Ok(self
            .instance(session)
            .await?
            .is_some_and(|(running, _)| running == instance))
    }

    async fn require(&self, place: PaneRef<'_>, instance: &str) -> Result<Pane> {
        self.pane(place, Some(instance))
            .await?
            .with_context(|| format!("the Zellij pane {} is gone", place.pane))
    }

    pub(crate) async fn clients(&self, session: &str) -> Result<Vec<String>> {
        let listed = self
            .session_listing(session, None, &["list-clients"], lists_clients)
            .await?;
        Ok(parse_clients(&listed))
    }

    pub(crate) async fn shown(&self, session: &str) -> Result<bool> {
        shown_in_any(|| async { Ok(!self.clients(session).await?.is_empty()) }).await
    }

    /// Every session's name, exited ones included, which Zellij would
    /// resurrect rather than create under that name.
    async fn session_names(&self) -> Result<Vec<String>> {
        let mut list = self.command();
        list.args(["list-sessions", "--no-formatting"]);
        let listed = reply(list).await?.answer().unwrap_or_default();
        Ok(parse_sessions(&listed))
    }

    /// Zellij drops tabs opened in a session no client shows. A tab whose
    /// opening has an unknown outcome is found once it shows.
    pub(crate) async fn open_tab(&self, session: &str, shell: &Shell<'_>) -> Result<Opened> {
        let before = self.panes(session).await?;
        let acted = self
            .act(session, None, || self.new_tab(session, shell))
            .await
            .context("open a Zellij tab")?;
        let tab = printed_tab(acted.printed(), &before);
        let pane = self
            .new_pane(session, |pane| opened_tab(pane, tab, shell.label, &before))
            .await
            .context("the new Zellij tab shows no pane")?;
        self.opened(session, pane.id).await
    }

    /// Zellij can list the pane only after it answers. Under load Zellij can
    /// open the pane and print nothing, or leave the opening's outcome unknown.
    pub(crate) async fn open_split(
        &self,
        beside: PaneRef<'_>,
        shell: &Shell<'_>,
    ) -> Result<Opened> {
        let number = pane_number(beside.pane)?;
        let before = self.panes(beside.session).await?;
        let acted = self
            .act(beside.session, None, || {
                self.new_split(beside.session, number, shell)
            })
            .await
            .context("open a Zellij pane")?;
        let printed = acted.printed().trim();
        let pane = self
            .new_pane(beside.session, |pane| {
                opened_split(pane, printed, beside.pane, &before)
            })
            .await
            .context("the new Zellij pane does not show")?;
        self.opened(beside.session, pane.id).await
    }

    pub(crate) async fn open_session(&self, shell: &Shell<'_>) -> Result<Opened> {
        let taken = self.session_names().await?;
        let session = free_session_name(shell.label, self.name_room(), &taken);
        run(self.new_session(&session, shell))
            .await
            .with_context(|| format!("create Zellij session {session}"))?;
        let pane = self
            .new_pane(&session, Pane::is_terminal)
            .await
            .with_context(|| format!("the Zellij session {session} shows no pane"))?;
        self.rename_tab(&session, &pane, shell.label).await?;
        self.opened(&session, pane.id).await
    }

    async fn new_pane(&self, session: &str, new: impl Fn(&Pane) -> bool) -> Result<Pane> {
        self.listing_shows(session, None, |panes| {
            panes.iter().find(|pane| new(pane)).cloned()
        })
        .await
    }

    async fn listing_shows<T>(
        &self,
        session: &str,
        instance: Option<&str>,
        shows: impl Fn(&[Pane]) -> Option<T>,
    ) -> Result<T> {
        let deadline = tokio::time::Instant::now() + PANE_WAIT;
        loop {
            let panes = self.panes_on(session, instance).await?;
            if let Some(shown) = shows(&panes) {
                return Ok(shown);
            }
            if tokio::time::Instant::now() >= deadline {
                bail!("Zellij lists {}", pane_ids(&panes));
            }
            tokio::time::sleep(PANE_POLL).await;
        }
    }

    fn new_tab(&self, session: &str, shell: &Shell<'_>) -> Command {
        let mut open = self.action(session);
        open.args(["new-tab", "--name"])
            .arg(shell.label)
            .arg("--cwd")
            .arg(shell.cwd);
        if !shell.focus {
            open.arg("--no-focus");
        }
        open.args(pane_command(shell));
        open
    }

    /// Zellij takes `beside` as the pane the command runs in.
    fn new_split(&self, session: &str, beside: &str, shell: &Shell<'_>) -> Command {
        let mut open = self.action(session);
        open.env(PANE_VAR, beside)
            .args(["new-pane", "--near-current-pane", "--direction", "right"])
            .arg("--name")
            .arg(shell.label)
            .arg("--cwd")
            .arg(shell.cwd);
        if !shell.focus {
            open.arg("--no-focus");
        }
        open.args(pane_command(shell));
        open
    }

    /// The Shoal variables of `shell`'s environment stay out of the session,
    /// whose every pane inherits its environment.
    fn new_session(&self, session: &str, shell: &Shell<'_>) -> Command {
        let mut create = self.command();
        create
            .args(["attach", "--create-background", session])
            .args(pane_command(shell))
            .current_dir(shell.cwd);
        env::without_shoal_variables(create.as_std_mut(), shell.env);
        create
    }

    fn name_room(&self) -> usize {
        let used = self
            .socket_dir
            .as_deref()
            .map_or(0, |dir| dir.as_os_str().len() + CONTRACT_DIR.len());
        MAX_SOCKET_PATH
            .saturating_sub(used)
            .clamp(1, MAX_SESSION_LEN)
    }

    async fn opened(&self, session: &str, pane: String) -> Result<Opened> {
        let (instance, socket_dir) = self
            .instance(session)
            .await?
            .with_context(|| format!("no Zellij server runs session {session}"))?;
        Ok(Opened {
            session: session.to_owned(),
            pane,
            instance,
            socket_dir,
        })
    }

    /// Text typed with an unknown outcome counts as typed: typing it again
    /// could type it twice.
    pub(crate) async fn write(&self, place: PaneRef<'_>, instance: &str, text: &str) -> Result<()> {
        self.require(place, instance).await?;
        self.act(place.session, Some(instance), || {
            let mut write = self.action(place.session);
            write
                .args(["write", "--pane-id", place.pane])
                .args(text.bytes().map(|byte| byte.to_string()));
            write
        })
        .await
        .with_context(|| format!("type into Zellij pane {}", place.pane))?;
        Ok(())
    }

    pub(crate) async fn capture(
        &self,
        place: PaneRef<'_>,
        instance: &str,
        lines: usize,
    ) -> Result<String> {
        self.require(place, instance).await?;
        let dump = || {
            let mut dump = self.action(place.session);
            dump.args(["dump-screen", "--full", "--pane-id", place.pane]);
            dump
        };
        let screen = self
            .answer(place.session, Some(instance), dump, shows_screen)
            .await
            .with_context(|| format!("read Zellij pane {}", place.pane))?
            .with_context(|| format!("the Zellij session {} ended", place.session))?;
        Ok(last_lines(&screen, lines))
    }

    /// A step with an unknown outcome counts as taken, as the server carries it
    /// out.
    pub(crate) async fn select(&self, session: &str, pane: &Pane) -> Result<()> {
        let tab = pane.tab.to_string();
        self.act(session, None, || {
            let mut go = self.action(session);
            go.args(["go-to-tab-by-id", &tab]);
            go
        })
        .await?;
        self.act(session, None, || {
            let mut focus = self.action(session);
            focus.args(["focus-pane-id", &pane.id]);
            focus
        })
        .await?;
        Ok(())
    }

    pub(crate) async fn switch_client(&self, from: &str, session: &str, pane: &str) -> Result<()> {
        self.act(from, None, || {
            let mut switch = self.action(from);
            switch.args(["switch-session", session, "--pane-id", pane]);
            switch
        })
        .await?;
        Ok(())
    }

    pub(crate) async fn attach(&self, session: &str, env: &Environment) -> Result<()> {
        let mut attach = self.command();
        attach
            .args(["attach", session])
            .stdin(std::process::Stdio::inherit());
        let status = attach.status().await.context("run zellij")?;
        crate::execution::reset_input_modes(env);
        ensure!(status.success(), "zellij exited with {status}");
        Ok(())
    }

    /// A renaming whose outcome is unknown is done once the tab shows the name.
    pub(crate) async fn rename_tab(&self, session: &str, pane: &Pane, name: &str) -> Result<()> {
        let acted = self
            .act(session, None, || self.renaming(session, pane.tab, name))
            .await
            .with_context(|| format!("rename Zellij tab {}", pane.tab))?;
        if acted == Acted::Unknown {
            self.tab_shows_name(session, pane.tab, name).await?;
        }
        Ok(())
    }

    fn renaming(&self, session: &str, tab: u64, name: &str) -> Command {
        let mut rename = self.action(session);
        rename
            .args(["rename-tab-by-id", &tab.to_string()])
            .arg(name);
        rename
    }

    async fn tab_shows_name(&self, session: &str, tab: u64, name: &str) -> Result<()> {
        self.listing_shows(session, None, |panes| {
            tab_named(panes, tab, name).then_some(())
        })
        .await
        .with_context(|| format!("the Zellij tab {tab} does not show its name"))
    }

    /// A session left with no pane ends, as Zellij ends a session whose last
    /// pane a client saw close. Without `instance` nothing tells the pane apart
    /// from a later one, so it stays.
    pub(crate) async fn close(&self, place: PaneRef<'_>, instance: Option<&str>) -> Result<()> {
        let Some(instance) = instance else {
            return Ok(());
        };
        if !self.on_instance(place.session, instance).await? {
            return Ok(());
        }
        let panes = self.panes_on(place.session, Some(instance)).await?;
        // The session ends instead of closing its last tab: a client shows
        // the session end with that tab, and a `zellij action` whose server
        // ends before answering never returns.
        if panes.iter().all(|pane| pane.id == place.pane) {
            return self.end_session(place.session, instance).await;
        }
        if let Some(pane) = panes.iter().find(|pane| pane.id == place.pane) {
            self.close_pane(place.session, instance, pane, &panes)
                .await?;
        }
        Ok(())
    }

    /// Zellij leaves a tab whose last pane closed while no client showed the
    /// session, so the tab closes with its last pane.
    async fn close_pane(
        &self,
        session: &str,
        instance: &str,
        pane: &Pane,
        panes: &[Pane],
    ) -> Result<()> {
        let acted = self
            .send(session, Some(instance), || {
                self.closing(session, pane, panes)
            })
            .await
            .with_context(|| format!("close Zellij pane {}", pane.id))?;
        if acted == Some(Acted::Unknown) {
            self.pane_closes(session, instance, pane).await?;
        }
        Ok(())
    }

    fn closing(&self, session: &str, pane: &Pane, panes: &[Pane]) -> Command {
        let mut close = self.action(session);
        if alone_in_tab(pane, panes) {
            close.args(["close-tab-by-id", &pane.tab.to_string()]);
        } else {
            close.args(["close-pane", "--pane-id", &pane.id]);
        }
        close
    }

    async fn pane_closes(&self, session: &str, instance: &str, pane: &Pane) -> Result<()> {
        self.listing_shows(session, Some(instance), |panes| {
            (!listed_in(pane, panes)).then_some(())
        })
        .await
        .with_context(|| format!("the Zellij pane {} does not close", pane.id))
    }

    async fn end_session(&self, session: &str, instance: &str) -> Result<()> {
        asked_while_running(
            || self.kill_session(session),
            || self.on_instance(session, instance),
        )
        .await
        .with_context(|| format!("end Zellij session {session}"))?;
        Ok(())
    }

    async fn kill_session(&self, session: &str) -> Result<Reply<()>> {
        let mut kill = self.command();
        kill.args(["kill-session", session]);
        let output = Run::new(kill).timeout(TIMEOUT).capture().await?;
        killed(&output).with_context(|| format!("end Zellij session {session}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Reply<T> {
    /// The session's server answered; for `kill-session`, also when no
    /// session runs at all.
    Answered(T),
    /// Zellij found no answering server of that name, or, for a pane
    /// listing, the server listed nothing.
    Unanswered,
    /// Zellij sent the action but stopped waiting for it after its own
    /// limit, so its outcome is unknown: the server may still carry it out.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Acted {
    Printed(String),
    /// Zellij stopped waiting for it, so the server may still carry it out:
    /// Shoal never sends it again, and settles it by what the session then
    /// shows where Shoal reads that.
    Unknown,
}

impl<T> Reply<T> {
    fn answer(self) -> Option<T> {
        match self {
            Self::Answered(answer) => Some(answer),
            Self::Unanswered | Self::Unknown => None,
        }
    }
}

impl Reply<String> {
    /// A listing whose outcome is unknown is asked again.
    fn listing(self, answered: fn(&str) -> bool) -> Self {
        match self {
            Self::Answered(printed) if answered(&printed) => Self::Answered(printed),
            Self::Answered(_) | Self::Unanswered | Self::Unknown => Self::Unanswered,
        }
    }

    /// An action counts as answered once Zellij sent it, whatever became of it.
    fn acted(self) -> Reply<Acted> {
        match self {
            Self::Answered(printed) => Reply::Answered(Acted::Printed(printed)),
            Self::Unanswered => Reply::Unanswered,
            Self::Unknown => Reply::Answered(Acted::Unknown),
        }
    }
}

impl Acted {
    fn printed(&self) -> &str {
        match self {
            Self::Printed(printed) => printed,
            Self::Unknown => "",
        }
    }
}

/// Zellij counts a session only when its server answers a probe in time, so it
/// can report a busy one as missing, and a running session can list no pane:
/// Shoal asks again while the server still runs. It checks before waiting, so a
/// session that ended is reported at once, and again after, so a session
/// restarted meanwhile is not asked under the IDs of the one it replaced.
async fn asked_while_running<T, Asked, Running>(
    mut ask: impl FnMut() -> Asked,
    mut running: impl FnMut() -> Running,
) -> Result<Option<T>>
where
    Asked: Future<Output = Result<Reply<T>>>,
    Running: Future<Output = Result<bool>>,
{
    for _ in 0..UNANSWERED_ATTEMPTS {
        if let Reply::Answered(answer) = ask().await? {
            return Ok(Some(answer));
        }
        if !running().await? {
            return Ok(None);
        }
        tokio::time::sleep(UNANSWERED_RETRY).await;
        if !running().await? {
            return Ok(None);
        }
    }
    bail!("the running session does not answer")
}

async fn shown_in_any<Asked>(mut ask: impl FnMut() -> Asked) -> Result<bool>
where
    Asked: Future<Output = Result<bool>>,
{
    for asked in 1..=CLIENTLESS_ASKS {
        if ask().await? {
            return Ok(true);
        }
        if asked < CLIENTLESS_ASKS {
            tokio::time::sleep(UNANSWERED_RETRY).await;
        }
    }
    Ok(false)
}

fn pane_command<'a>(shell: &Shell<'a>) -> Vec<&'a str> {
    if shell.command.is_empty() {
        return Vec::new();
    }
    let mut args = vec!["--close-on-exit", "--"];
    args.extend(shell.command.iter().map(String::as_str));
    args
}

async fn run(command: Command) -> Result<String> {
    let output = Run::new(command).timeout(TIMEOUT).checked().await?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

async fn reply(command: Command) -> Result<Reply<String>> {
    listed(&Run::new(command).timeout(TIMEOUT).capture().await?)
}

/// Some commands print Zellij's message to stdout.
/// Zellij can report the session missing and still succeed, printing the
/// sessions it found in place of the listing.
fn listed(output: &Output) -> Result<Reply<String>> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let error = crate::subprocess::diagnostic(&output.stderr);
    if nothing_to_list(&error) || (!output.status.success() && nothing_to_list(&stdout)) {
        return Ok(Reply::Unanswered);
    }
    if !output.status.success() && outcome_unknown(&error) {
        return Ok(Reply::Unknown);
    }
    if output.status.success() {
        return Ok(Reply::Answered(stdout.into_owned()));
    }
    let reason = if error.trim().is_empty() {
        crate::subprocess::diagnostic(&output.stdout)
    } else {
        error
    };
    bail!("zellij failed: {}", reason.trim())
}

pub(crate) fn place_id(session: &str, pane: &str) -> String {
    format!("{session}:{pane}")
}

/// The session and pane a place ID names; the session may hold `:`, the
/// pane never does.
pub(crate) fn parse_place(id: &str) -> Option<PaneRef<'_>> {
    let (session, pane) = id.rsplit_once(':')?;
    (!session.is_empty() && pane.starts_with("terminal_")).then_some(PaneRef { session, pane })
}

pub(crate) fn pane_of_number(number: &str) -> Option<String> {
    number
        .parse::<u64>()
        .ok()
        .map(|number| format!("terminal_{number}"))
}

fn pane_number(pane: &str) -> Result<&str> {
    pane.strip_prefix("terminal_")
        .filter(|number| number.parse::<u64>().is_ok())
        .with_context(|| format!("invalid Zellij pane {pane}"))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
}

fn servers_of(session: &str, socket_dir: Option<&Path>) -> Result<Vec<Server>> {
    let listening = details::own_command_lines()?
        .iter()
        .filter_map(listening)
        .filter(|listening| {
            socket_dir.is_none_or(|dir| same_dir(dir, &listening.server.socket_dir))
        })
        .collect();
    Ok(serving(listening, session, |pid| {
        details::variable(pid, SESSION_VAR)
    }))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn served_in(socket_dir: &Path) -> Result<Vec<String>> {
    let names: std::collections::BTreeSet<_> = details::own_command_lines()?
        .iter()
        .filter_map(listening)
        .filter(|listening| same_dir(socket_dir, &listening.server.socket_dir))
        .map(|listening| {
            details::variable(listening.server.pid, SESSION_VAR).unwrap_or(listening.socket)
        })
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    Ok(names.into_iter().collect())
}

/// A server's command line is `zellij --server <socket
/// dir>/<contract>/<socket>`.
fn listening(process: &CommandLine) -> Option<Listening> {
    let (program, arguments) = process.arguments.split_first()?;
    if Path::new(program).file_name()? != "zellij" {
        return None;
    }
    let socket = arguments
        .iter()
        .skip_while(|argument| *argument != "--server")
        .nth(1)?;
    let socket = Path::new(socket);
    Some(Listening {
        server: Server {
            pid: process.pid,
            parent: process.parent,
            socket_dir: socket.parent()?.parent()?.to_owned(),
        },
        socket: socket.file_name()?.to_owned(),
    })
}

/// Zellij before 0.46 names a server's socket after its session; later ones
/// name it by an ID, and the session's name is the one its server started with,
/// which `started_as` reads.
fn serving(
    listening: Vec<Listening>,
    session: &str,
    started_as: impl Fn(u32) -> Option<OsString>,
) -> Vec<Server> {
    let (named, others): (Vec<_>, Vec<_>) = listening
        .into_iter()
        .partition(|listening| listening.socket == session);
    let servers = if named.is_empty() {
        others
            .into_iter()
            .filter(|listening| {
                started_as(listening.server.pid).is_some_and(|name| name == session)
            })
            .collect()
    } else {
        named
    };
    servers
        .into_iter()
        .map(|listening| listening.server)
        .collect()
}

/// The children a server forks to start a pane's command carry the server's
/// command line until they exec it.
fn without_forks(servers: Vec<Server>) -> Vec<Server> {
    let pids: HashSet<u32> = servers.iter().map(|server| server.pid).collect();
    servers
        .into_iter()
        .filter(|server| !pids.contains(&server.parent))
        .collect()
}

fn parse_panes(listed: &str) -> Result<Vec<Pane>> {
    if listed.trim().is_empty() {
        return Ok(Vec::new());
    }
    let listed: Vec<Listed> = serde_json::from_str(listed).with_context(|| {
        let printed = crate::subprocess::diagnostic(listed.as_bytes());
        format!("invalid Zellij panes: {}", printed.trim())
    })?;
    Ok(listed
        .into_iter()
        .filter(|pane| !pane.is_plugin || !(pane.is_suppressed || in_layout(pane)))
        .map(|pane| Pane {
            id: format!(
                "{}_{}",
                if pane.is_plugin { "plugin" } else { "terminal" },
                pane.id
            ),
            tab: pane.tab_id,
            tab_name: pane.tab_name,
            command: pane.pane_command,
            exited: pane.exited,
        })
        .collect())
}

/// A header heads even a listing of no client: under load a command can return
/// before its answer, or print the answer to another command.
fn lists_clients(listed: &str) -> bool {
    listed.starts_with("CLIENT_ID ")
}

/// A session lists no pane before it lays out its first tab, and a busy one can
/// list none, though every tab holds a pane or its layout's plugins. A
/// number is the answer to another command, such as the tab `new-tab`
/// opened: Zellij can hand a command the answer to one that returned
/// before it. What is no JSON counts, so that reading it reports it.
fn lists_panes(listed: &str) -> bool {
    match serde_json::from_str::<serde_json::Value>(listed) {
        Ok(serde_json::Value::Array(panes)) => !panes.is_empty(),
        Ok(serde_json::Value::Number(_)) => false,
        Ok(_) => true,
        Err(_) => !listed.trim().is_empty(),
    }
}

/// Every screen dumps at least its end of line, and under load Zellij can let
/// the command return before its answer, printing nothing.
fn shows_screen(printed: &str) -> bool {
    !printed.is_empty()
}

/// A server never reuses a tab's number.
/// Under load Zellij can print nothing once the tab is open, or the answer
/// to an earlier command, which it hands to the next one when that command
/// returned before it.
fn printed_tab(printed: &str, before: &[Pane]) -> Option<u64> {
    let tab = printed.trim().parse().ok()?;
    (!before.iter().any(|old| old.tab == tab)).then_some(tab)
}

fn opened_tab(pane: &Pane, tab: Option<u64>, label: &str, before: &[Pane]) -> bool {
    pane.is_terminal()
        && tab.map_or_else(
            || pane.tab_name == label && !listed_in(pane, before),
            |tab| pane.tab == tab,
        )
}

fn opened_split(pane: &Pane, printed: &str, beside: &str, before: &[Pane]) -> bool {
    if printed.starts_with("terminal_") && !before.iter().any(|old| old.id == printed) {
        return pane.id == printed;
    }
    let tab = before
        .iter()
        .find(|old| old.id == beside)
        .map(|old| old.tab);
    pane.is_terminal() && Some(pane.tab) == tab && !listed_in(pane, before)
}

/// A server never reuses a pane's number.
fn listed_in(pane: &Pane, panes: &[Pane]) -> bool {
    panes.iter().any(|listed| listed.id == pane.id)
}

fn tab_named(panes: &[Pane], tab: u64, name: &str) -> bool {
    panes
        .iter()
        .any(|pane| pane.tab == tab && pane.tab_name == name)
}

fn alone_in_tab(pane: &Pane, panes: &[Pane]) -> bool {
    panes
        .iter()
        .all(|other| other.id == pane.id || other.tab != pane.tab)
}

fn pane_ids(panes: &[Pane]) -> String {
    if panes.is_empty() {
        return "none".to_owned();
    }
    panes
        .iter()
        .map(|pane| pane.id.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn in_layout(pane: &Listed) -> bool {
    pane.plugin_url
        .as_deref()
        .is_some_and(|url| LAYOUT_PLUGINS.contains(&url.strip_prefix("zellij:").unwrap_or(url)))
}

fn parse_clients(listed: &str) -> Vec<String> {
    listed
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().nth(1))
        .map(str::to_owned)
        .collect()
}

fn parse_sessions(listed: &str) -> Vec<String> {
    listed
        .lines()
        .filter_map(|line| line.rsplit_once(" [Created "))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// Zellij keeps no `/` in a name, and the name leaves `room` bytes in the
/// socket path for the `-2`, `-3` it takes while taken.
fn free_session_name(label: &str, room: usize, taken: &[String]) -> String {
    let label = label.replace('/', "_");
    let named = |n: u32| {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let mut end = room.saturating_sub(suffix.len()).min(label.len());
        while !label.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}{suffix}", label[..end].trim_end())
    };
    (1..)
        .map(named)
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| named(1))
}

fn last_lines(screen: &str, lines: usize) -> String {
    let shown: Vec<&str> = screen.trim_end().lines().collect();
    let start = shown.len().saturating_sub(lines);
    let mut text = shown[start..].join("\n");
    text.push('\n');
    text
}

fn parse_version(output: &str) -> Option<(u32, u32)> {
    let version = output.trim().strip_prefix("zellij ")?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor: String = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Some((major, minor.parse().ok()?))
}

fn nothing_to_list(message: &str) -> bool {
    message.contains("There is no active session")
        || message.contains("No active zellij sessions found")
        || message.contains("' not found")
}

/// Zellij gives an action a second before it stops waiting.
fn outcome_unknown(message: &str) -> bool {
    message.contains("its outcome is unknown")
}

/// Zellij says on stdout when no session of the name answered among the others;
/// when it finds no session at all, nothing is left to end.
fn killed(output: &Output) -> Result<Reply<()>> {
    if !output.status.success()
        && String::from_utf8_lossy(&output.stdout).contains("No session named ")
    {
        return Ok(Reply::Unanswered);
    }
    listed(output)?;
    Ok(Reply::Answered(()))
}

/// Zellij panes carry no Shoal labels, so the daemon's records of the panes
/// Shoal created are the proof of ownership: discovery finds none, and a
/// close needs a recorded pane, which is Shoal's while it is open on the
/// server instance the record names.
pub(super) struct Cleanup;

impl super::Host for Cleanup {
    fn name(&self) -> super::HostName {
        super::HostName::Zellij
    }

    fn ensure_installed(&self, _env: &Environment) -> Result<()> {
        ensure!(
            Tool::Zellij.installed(),
            "zellij is not installed or not on PATH"
        );
        Ok(())
    }

    fn server(&self, data: &BTreeMap<String, String>) -> String {
        data.get(SOCKET_DIR).cloned().unwrap_or_default()
    }

    fn sessions<'a>(&'a self, _state: &'a Path) -> BoxFuture<'a, Result<Vec<super::Session>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn close<'a>(
        &'a self,
        _state: &'a Path,
        place: &'a super::Origin,
        _owner: &'a super::Owner,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            ensure!(
                place.owned,
                "Shoal did not create Zellij pane {}",
                place.id()
            );
            let pane = parse_place(place.id())
                .with_context(|| format!("invalid Zellij place {}", place.id()))?;
            Zellij::recorded(&place.data)
                .reaching(pane.session)
                .await?
                .close(pane, place.instance.as_deref())
                .await
        })
    }
}

#[cfg(test)]
mod tests;
