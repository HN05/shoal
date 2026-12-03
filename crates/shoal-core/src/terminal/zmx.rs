//! zmx as a terminal host: sessions that keep terminal agents running after
//! their terminal closes. See `docs/design/terminals.md`.
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    io::IsTerminal,
    path::Path,
    process::ExitStatus,
};

use anyhow::{Context as _, Result, bail};
use futures_util::future::BoxFuture;
use tokio::process::Command;

use super::{
    Demo, Host, Owner, OwnerKind, PlaceState, Session, Start, Watched,
    host::{Attaches, Closes, Demos, Nested, Nests, Places, Sessions, Types, Watches},
};
use crate::{
    env::{self, Environment},
    sessions::{
        HostName, Origin,
        zmx::{CHAT_LABEL, CREATED, Fields, WORKSPACE_LABEL, field, find, kill, list},
    },
    subprocess::Run,
    tools::{Tool, ensure_program},
};

mod rerun;

/// zmx sets this inside a session; a launch there runs in place.
const SESSION_VAR: &str = "ZMX_SESSION";
/// zmx names its socket after the session, and `sun_path` is short on macOS.
const MAX_NAME_LEN: usize = 32;

/// zmx keeps agents in sessions that outlive the caller's terminal, outside
/// Herdr panes.
pub(super) struct Zmx;

impl Host for Zmx {
    fn name(&self) -> HostName {
        HostName::Zmx
    }

    fn serves(&self, env: &Environment) -> bool {
        in_session(env)
    }

    fn ensure_installed(&self, _env: &Environment) -> Result<()> {
        ensure_program("background launch", Tool::Zmx.program())
    }

    fn places(&self) -> Option<&dyn Places> {
        Some(self)
    }

    fn watches(&self) -> Option<&dyn Watches> {
        Some(self)
    }

    fn closes(&self) -> Option<&dyn Closes> {
        Some(self)
    }

    fn sessions(&self) -> Option<&dyn Sessions> {
        Some(self)
    }

    fn launches_sessions(&self) -> Option<&dyn Attaches> {
        Some(self)
    }

    fn attaches(&self, env: &Environment) -> Option<&dyn Attaches> {
        self.launches_sessions().filter(|_| on_terminal(env))
    }

    fn demos(&self) -> Option<&dyn Demos> {
        Some(self)
    }

    fn nests(&self) -> Option<&dyn Nests> {
        Some(self)
    }

    fn types(&self) -> Option<&dyn Types> {
        Some(self)
    }
}

impl Places for Zmx {
    /// A detached session; a focused start runs in one this terminal
    /// attaches to instead.
    fn open<'a>(&'a self, start: &'a Start<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(async move {
            let session = start_detached(start).await?;
            Ok(Origin::created(HostName::Zmx, session))
        })
    }

    /// The session, attached to this terminal until the user detaches or it
    /// ends.
    fn show<'a>(
        &'a self,
        place: &'a Origin,
        _name: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(attach(place.id(), env))
    }

    fn background_places(&self) -> &'static str {
        "detached zmx sessions"
    }

    fn background_place(&self, _name: &str) -> String {
        "in a detached zmx session; `shoal attach` offers it".into()
    }

    /// The session the process that inherited `env` runs in, which the
    /// daemon records for its executions and chats so `shoal attach` finds
    /// them there.
    fn origin(&self, env: &Environment) -> Option<Origin> {
        Some(Origin {
            host: HostName::Zmx,
            group: None,
            place: Some(env.nonempty(SESSION_VAR)?.to_owned()),
            data: BTreeMap::new(),
            owned: false,
            instance: None,
            nested: None,
        })
    }

    fn place_variables(&self) -> &'static [&'static str] {
        &[SESSION_VAR]
    }

    /// The session stays open with what its shell made of the command.
    fn stalled_start<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Option<String>> {
        Box::pin(stalled_start(place.id()))
    }

    /// Only a session waiting at a shell for its agent, which stopped to
    /// continue there.
    fn run_in_place<'a>(
        &'a self,
        state: &'a Path,
        place: &'a Origin,
        argv: &'a [OsString],
        env: &'a [(&'a str, String)],
        inherited: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(rerun::rerun_awaited(state, place, argv, env, inherited))
    }

    fn await_rerun<'a>(
        &'a self,
        state: &'a Path,
        place: &'a Origin,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(rerun::mark_awaiting(state, place.id(), env))
    }

    /// A detached session ends with its agent, leaving no shell.
    fn places_keep_shells(&self) -> bool {
        false
    }

    /// A session cannot show another session to its terminal.
    fn opens_beside_own(&self) -> bool {
        false
    }
}

impl Watches for Zmx {
    /// zmx reuses session names, so a session is told apart by its process
    /// and creation time.
    fn place_instance<'a>(
        &'a self,
        place: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async move { Ok(find(&list().await?, place)?.map(instance)) })
    }

    /// zmx reads no agent state, so a session is only open or gone. A later
    /// session under the same name counts as gone, and one zmx cannot reach
    /// as neither.
    fn place_state<'a>(
        &'a self,
        place: &'a Watched,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<PlaceState>> {
        Box::pin(async move {
            let sessions = list().await?;
            Ok(if hosts(&sessions, place)? {
                PlaceState::Open(None)
            } else {
                PlaceState::Gone
            })
        })
    }
}

impl Closes for Zmx {
    fn close_place<'a>(
        &'a self,
        place: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(kill(place))
    }
}

impl Sessions for Zmx {
    /// The session under the recorded name, while zmx keeps it.
    fn session_at<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>> {
        Box::pin(async move { Ok(sessions_at(&[place]).await?.pop().flatten()) })
    }

    /// One listing answers for every place.
    fn sessions_at<'a>(
        &'a self,
        places: &'a [&'a Origin],
    ) -> BoxFuture<'a, Result<Vec<Option<Session>>>> {
        Box::pin(sessions_at(places))
    }

    fn left_running<'a>(&'a self, session: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Ok(list().await?.iter().any(|(name, _)| name == session)) })
    }

    fn label_current<'a>(
        &'a self,
        state: &'a Path,
        owner: Owner<'a>,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(label_current(state, owner, env))
    }
}

impl Attaches for Zmx {
    fn run_agent<'a>(
        &'a self,
        start: &'a Start<'a>,
        owner: Owner<'a>,
        agent: &'a crate::agent::Agent,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(run(start, owner, agent))
    }

    fn launcher_program(&self) -> &'static str {
        Tool::Zmx.program()
    }
}

impl Demos for Zmx {
    fn start_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Origin>> {
        Box::pin(start_demo(demo))
    }

    fn demo_screen<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<String>> {
        Box::pin(demo_screen(place.id()))
    }
}

impl Nests for Zmx {
    fn nest_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Nested>> {
        Box::pin(nest_demo(demo))
    }
}

impl Types for Zmx {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(send_keys(place.id(), keys))
    }
}

/// Whether the process that inherited `env` could attach a new session: a
/// terminal outside zmx.
fn on_terminal(env: &Environment) -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !in_session(env)
}

/// Whether the process that inherited `env` runs in a zmx session.
fn in_session(env: &Environment) -> bool {
    env.is_set(SESSION_VAR)
}

/// Start `start`, `agent`'s tracked execution for `owner`, in a new session
/// and attach this terminal to it, returning the session. zmx does not
/// report the agent's exit status; the daemon still records the exit.
async fn run(start: &Start<'_>, owner: Owner<'_>, agent: &crate::agent::Agent) -> Result<String> {
    // Launches check zmx before any work; resumed agents reach it here.
    ensure_zmx(agent.name()).await?;
    let name = unused_name(start.label).await?;
    let mut zmx = Command::new(Tool::Zmx.program());
    crate::env::hand_down(zmx.as_std_mut());
    zmx.arg("attach").arg("--labels").arg(format!(
        "{} {CREATED} {}",
        owner_label(owner),
        crate::sessions::zmx::state_label(start.state)?
    ));
    attach_new(&mut zmx, &name, start);
    ended(zmx.status().await.context("run zmx")?, start.inherited)?;
    Ok(name)
}

/// Have `zmx attach` create the session `name` running `start`'s command.
/// A session nested in another host's place keeps that place's variables
/// and is marked nested, so Shoal there takes the place for its own.
fn attach_new(zmx: &mut Command, name: &str, start: &Start<'_>) {
    zmx.arg(name)
        .args(start.argv)
        .current_dir(start.cwd)
        .envs(start.env.iter().map(|(name, value)| (name, value)))
        .env_remove(env::SHELL_DIRECTIVE);
    let dropped = match start.nested_in {
        Some(outer) => super::hosts::nested_session_variables(HostName::Zmx, outer),
        None => super::hosts::foreign_place_variables(HostName::Zmx),
    };
    for variable in dropped {
        zmx.env_remove(variable);
    }
    if start.nested_in.is_some() {
        zmx.env(env::NESTED_SESSION, HostName::Zmx.as_str());
    }
}

/// Refuse `what`, which starts a session, without a zmx Shoal supports.
async fn ensure_zmx(what: &str) -> Result<()> {
    ensure_program(what, Tool::Zmx.program())?;
    crate::sessions::zmx::ensure_supported().await
}

/// A name for a new session called `label` that no session zmx keeps has.
async fn unused_name(label: &str) -> Result<String> {
    let taken = list().await?.into_iter().map(|session| session.0).collect();
    Ok(free_name(label, &taken))
}

/// Run `start` in a new detached session, as if typed at its shell, since
/// zmx gives commands it runs itself no terminal input. That shell is zmx's
/// bash, so the session ends once the command succeeds, which it does once
/// its agent or workspace shell has run, and otherwise becomes the user's
/// login shell to show why it failed. `start`'s variables reach that shell,
/// inert there. Returns the session's name.
async fn start_detached(start: &Start<'_>) -> Result<String> {
    ensure_zmx("background launch").await?;
    let name = unused_name(start.label).await?;
    run_in_new_session(
        (&name, start.cwd),
        start.argv,
        start.inherited,
        &NewSession {
            environment: start.env,
            labels: vec![
                CREATED.into(),
                crate::sessions::zmx::state_label(start.state)?,
            ],
            keep_failed_shell: true,
            ..Default::default()
        },
    )
    .await?;
    Ok(name)
}

/// Start `demo` in a new detached session, whose worker ends the session
/// once the demo stops.
async fn start_demo(demo: &Demo<'_>) -> Result<Origin> {
    ensure_zmx("demo").await?;
    let session = unused_name(demo.label).await?;
    let place = Origin::created(HostName::Zmx, session.clone());
    run_in_new_session(
        (&session, demo.cwd),
        &(demo.worker)(&place)?,
        demo.inherited,
        &NewSession {
            environment: demo.env,
            clear: super::host::NOT_INHERITED_BY_DEMOS,
            labels: demo_labels(demo)?,
            ..Default::default()
        },
    )
    .await?;
    Ok(place)
}

/// A new session for `demo`, which runs in another host's place, and the
/// `zmx attach` that creates it there, labelled as a session of its own
/// would be; the session ends with the demo's worker.
async fn nest_demo(demo: &Demo<'_>) -> Result<Nested> {
    ensure_zmx("demo").await?;
    let session = unused_name(demo.label).await?;
    let labels = demo_labels(demo)?.join(" ");
    let command = [Tool::Zmx.program(), "attach", "--labels", &labels, &session]
        .map(OsString::from)
        .to_vec();
    Ok(Nested {
        session: Origin::created(HostName::Zmx, session),
        command,
    })
}

/// The labels of `demo`'s session: its workspace's, Shoal's and the
/// demo's own.
fn demo_labels(demo: &Demo<'_>) -> Result<Vec<String>> {
    Ok(vec![
        owner_label(Owner::Workspace(demo.workspace)),
        CREATED.into(),
        format!("shoal.demo={}", demo.launch),
        crate::sessions::zmx::state_label(demo.state)?,
    ])
}

/// A detached session's shell setup and ownership labels.
#[derive(Default)]
struct NewSession<'a> {
    environment: &'a [(&'a str, String)],
    clear: &'a [&'a str],
    labels: Vec<String>,
    keep_failed_shell: bool,
}

/// Create a session named `name` at `cwd`, then hand its shell the worker,
/// for the process that inherited `env`. A failed handoff closes the
/// session so it cannot leave an idle shell behind. Keep reassignment out
/// until the handoff and any verified error cleanup finish.
async fn run_in_new_session(
    (name, cwd): (&str, &Path),
    argv: &[OsString],
    env: &Environment,
    launch: &NewSession<'_>,
) -> Result<()> {
    let words = worker_words(argv)?;
    let _server = crate::sessions::zmx::ownership_lock(env).await?;
    create_session(name, cwd, launch).await?;
    let created = cleanup_instance(name).await?;
    let result = start_session_worker(name, &words, launch).await;
    if result.is_err() {
        let _ = close_failed_session(name, created.as_deref()).await;
    }
    result
}

/// A failed handoff may outlive its session. Unknown or replaced instances do
/// not authorize closing whatever now has the name.
async fn close_failed_session(name: &str, created: Option<&str>) -> Result<()> {
    if let Some(created) = created
        && cleanup_instance(name).await?.as_deref() == Some(created)
    {
        kill(name).await?;
    }
    Ok(())
}

async fn cleanup_instance(name: &str) -> Result<Option<String>> {
    Ok(find(&list().await?, name)?.and_then(|fields| {
        field(fields, "pid").filter(|value| !value.is_empty())?;
        field(fields, "created").filter(|value| !value.is_empty())?;
        Some(instance(fields))
    }))
}

fn worker_words(argv: &[OsString]) -> Result<Vec<&str>> {
    argv.iter()
        .map(|arg| arg.to_str().context("Shoal command path is not UTF-8"))
        .collect()
}

async fn create_session(name: &str, cwd: &Path, launch: &NewSession<'_>) -> Result<()> {
    let mut create = Command::new(Tool::Zmx.program());
    crate::env::hand_down(create.as_std_mut());
    create
        .args(["run", name, "-d", "true"])
        .current_dir(cwd)
        .envs(launch.environment.iter().map(|(name, value)| (name, value)))
        .stdin(std::process::Stdio::null());
    for name in launch
        .clear
        .iter()
        .copied()
        .chain(super::hosts::foreign_place_variables(HostName::Zmx))
    {
        create.env_remove(name);
    }
    Run::new(create)
        .checked()
        .await
        .context("create a zmx session")?;
    Ok(())
}

async fn start_session_worker(name: &str, words: &[&str], launch: &NewSession<'_>) -> Result<()> {
    label_session(name, &launch.labels).await?;
    send_session_worker(name, words, launch).await
}

async fn label_session(name: &str, labels: &[String]) -> Result<()> {
    if labels.is_empty() {
        return Ok(());
    }
    let mut set = Command::new(Tool::Zmx.program());
    crate::env::hand_down(set.as_std_mut());
    set.args(["set", name]).args(labels);
    Run::new(set)
        .checked()
        .await
        .context("label the zmx session")?;
    Ok(())
}

async fn send_session_worker(name: &str, words: &[&str], launch: &NewSession<'_>) -> Result<()> {
    let mut send = Command::new(Tool::Zmx.program());
    crate::env::hand_down(send.as_std_mut());
    send.args(["send", name])
        .arg(session_command(words, launch));
    Run::new(send)
        .checked()
        .await
        .context("start Shoal in its zmx session")?;
    Ok(())
}

/// A demo always ends its shell; other launches keep failures visible there.
fn session_command(words: &[&str], launch: &NewSession<'_>) -> String {
    // A session zmx started elsewhere may carry these variables anyway.
    let unset = if launch.clear.is_empty() {
        String::new()
    } else {
        format!("unset {}; ", launch.clear.join(" "))
    };
    let finish = if launch.keep_failed_shell {
        " && exit; exec \"$SHELL\" -l"
    } else {
        "; exit"
    };
    format!(
        "{unset}{}=1 {}{finish}\r",
        env::ENDS_SESSION,
        crate::shell::quote(words)
    )
}

/// How the user looks at `session`, whose start never ran its command, and
/// the last lines of its screen, which tell why, such as a shell that
/// discarded the typed command at login.
async fn stalled_start(session: &str) -> Option<String> {
    let look = format!(
        "its zmx session {session} stays open: `zmx attach {session}` opens it and `zmx history {session}` shows its output"
    );
    let mut history = Command::new(Tool::Zmx.program());
    crate::env::hand_down(history.as_std_mut());
    history.args(["history", session, "--screen"]);
    let screen = Run::new(history).checked().await.ok();
    let lines = screen.map(|output| last_lines(&String::from_utf8_lossy(&output.stdout)));
    Some(match lines.filter(|lines| !lines.is_empty()) {
        Some(lines) => format!("{look}; its screen ends:\n{lines}"),
        None => look,
    })
}

/// How many lines of a stalled start's screen its error shows.
const STALLED_SCREEN_LINES: usize = 10;

/// The last [`STALLED_SCREEN_LINES`] of `screen` up to its last line with
/// text.
fn last_lines(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let end = (lines.iter())
        .rposition(|line| !line.is_empty())
        .map_or(0, |at| at + 1);
    lines[end.saturating_sub(STALLED_SCREEN_LINES)..end].join("\n")
}

/// The session's scrollback as plain text.
async fn demo_screen(session: &str) -> Result<String> {
    let mut history = Command::new(Tool::Zmx.program());
    crate::env::hand_down(history.as_std_mut());
    history.args(["history", session]);
    let output = Run::new(history)
        .checked()
        .await
        .context("read the demo's screen")?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Type `keys` into the session as they are, control characters included.
async fn send_keys(session: &str, keys: &str) -> Result<()> {
    let mut send = Command::new(Tool::Zmx.program());
    crate::env::hand_down(send.as_std_mut());
    send.args(["send", session, keys])
        .stdin(std::process::Stdio::null());
    Run::new(send)
        .checked()
        .await
        .context("type into the zmx session")?;
    Ok(())
}

/// Label the zmx session the process that inherited `env` runs in, when it
/// runs in one, as `owner`'s, so cleanup closes it with `owner` and not with
/// the owner it was created for, which would end `owner`'s agent.
async fn label_current(state: &Path, owner: Owner<'_>, env: &Environment) -> Result<()> {
    let Some(session) = env.var_os(SESSION_VAR) else {
        return Ok(());
    };
    let _server = crate::sessions::zmx::ownership_lock(env).await?;
    let mut set = Command::new(Tool::Zmx.program());
    crate::env::hand_down(set.as_std_mut());
    set.arg("set")
        .arg(session)
        .args(replacement_labels(owner).split(' '))
        .arg(crate::sessions::zmx::state_label(state)?);
    Run::new(set)
        .checked()
        .await
        .context("label the zmx session")?;
    Ok(())
}

/// Attach this terminal to `session` until the user detaches or it ends.
async fn attach(session: &str, env: &Environment) -> Result<()> {
    ensure_program("attach", Tool::Zmx.program())?;
    let mut zmx = Command::new(Tool::Zmx.program());
    crate::env::hand_down(zmx.as_std_mut());
    let status = zmx
        .args(["attach", session])
        .status()
        .await
        .context("run zmx")?;
    ended(status, env)
}

/// Restore the terminal after zmx left it, refusing a failed zmx.
fn ended(status: ExitStatus, env: &Environment) -> Result<()> {
    crate::execution::reset_input_modes(env);
    if !status.success() {
        bail!("zmx exited with {status}");
    }
    Ok(())
}

/// The session each of `places` names, with its attached terminals, while
/// zmx keeps it, from one listing. A later session under its name is another
/// one.
async fn sessions_at(places: &[&Origin]) -> Result<Vec<Option<Session>>> {
    let sessions = list().await?;
    places
        .iter()
        .map(|place| {
            Ok(find(&sessions, place.id())?
                .filter(|fields| is_instance(fields, place))
                .map(|fields| {
                    let clients = field(fields, "clients")
                        .and_then(|clients| clients.parse().ok())
                        .unwrap_or(0);
                    Session::open(place.id().to_owned(), clients, place)
                }))
        })
        .collect()
}

/// Whether the session with `fields` under `place`'s name is `place`, the
/// instance it recorded when it has one.
fn is_instance(fields: &Fields, place: &Origin) -> bool {
    place
        .instance
        .as_ref()
        .is_none_or(|recorded| *recorded == instance(fields))
}

/// Whether `sessions` list the watched session: under its name, labelled
/// with its workspace, and the instance the watch began with.
fn hosts(sessions: &[(String, Fields)], place: &Watched) -> Result<bool> {
    Ok(find(sessions, &place.id)?.is_some_and(|fields| {
        field(fields, WORKSPACE_LABEL) == Some(place.workspace.as_str())
            && place
                .instance
                .as_ref()
                .is_none_or(|instance| *instance == self::instance(fields))
    }))
}

fn instance(fields: &Fields) -> String {
    let value = |key| field(fields, key).unwrap_or_default();
    format!("{}:{}", value("pid"), value("created"))
}

fn owner_label(owner: Owner<'_>) -> String {
    let key = match owner.kind() {
        OwnerKind::Workspace => WORKSPACE_LABEL,
        OwnerKind::Chat => CHAT_LABEL,
    };
    format!("{key}={}", owner.id())
}

/// Replace Shoal ownership in a reused session without touching user labels.
/// Empty values remove labels in the same zmx set request.
fn replacement_labels(owner: Owner<'_>) -> String {
    let obsolete = match owner.kind() {
        OwnerKind::Workspace => CHAT_LABEL,
        OwnerKind::Chat => WORKSPACE_LABEL,
    };
    format!("{} {obsolete}= shoal.demo=", owner_label(owner))
}

/// `label`, a workspace's directory name or a chat's opaque one, cleaned up as a
/// directory's name is and shortened to fit a socket path, then suffixed
/// `-2`, `-3`, ... past sessions that already use it.
fn free_name(label: &str, taken: &HashSet<String>) -> String {
    let base = shoal_protocol::space_names::directory_name(label);
    let base: String = base.chars().take(MAX_NAME_LEN).collect();
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|name| !taken.contains(name))
        .expect("an unused suffix exists")
}

#[cfg(test)]
mod tests;
