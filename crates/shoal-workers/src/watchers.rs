//! The detached watcher that closes a workspace's place once its agent's
//! final turn finished.
use crate::paths::StateFiles;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::status::Inspection;
use std::{
    cell::{Cell, RefCell},
    future::Future,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};

use anyhow::{Context as _, Result};

use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    env::{self, Environment},
    installed,
    paths::Paths,
    sessions::{HostName, Origin, OriginExt as _, PlaceClose, PlaceOwnership},
    state::AgentState,
    terminal::{Host, PlaceState, Watched, Watches, hosts, named, origin_here},
    workers,
};
use shoal_protocol::space_names::SpaceSelector;

mod recorded;

use recorded::RecordedWatch;

/// Who closes a watched place once its workspace is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtRemoval {
    /// The daemon, which records the place, as the workspace's or another
    /// owner's, or whose host labels it as the workspace's.
    Daemon,
    /// The watcher, for a place the daemon does not know.
    Watcher,
}

/// Start a detached watcher that closes `place` of `host` with `workspace`.
/// It records which instance of the place it watches and the kept
/// completion, if any, that the agent starts under, so a restart of the
/// watcher keeps both. It inherits the place's shell directive to remove it
/// with the place, whose shell may close before a prompt consumes it.
pub async fn start_watcher(
    caller: Caller<'_>,
    host: &dyn Host,
    place: &str,
    workspace: &SpaceId,
) -> Result<()> {
    let paths = caller.paths;
    let instance = match host.watches() {
        Some(watches) => watches.place_instance(place, caller.env).await?,
        None => None,
    };
    let kept_at = kept_completion(paths, workspace).await?;
    let argv = workers::internal_command(
        paths,
        caller.json,
        workers::Worker::PlaceWatch {
            host: host.name(),
            workspace,
            place,
            instance: instance.as_deref(),
            kept_at: kept_at.as_deref(),
        },
    )?;
    spawn_detached(paths, &argv)
        .with_context(|| format!("watch the workspace to close its {} place", host.name()))
}

/// Start `argv` in its own session, apart from this process and its terminal.
fn spawn_detached(paths: &CommandPaths, argv: &[std::ffi::OsString]) -> std::io::Result<()> {
    workers::detached_command(argv)
        .current_dir(&paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// The HEAD of `workspace`'s kept completion, if it has one.
async fn kept_completion(paths: &CommandPaths, workspace: &SpaceId) -> Result<Option<String>> {
    let inspection = crate::client::workspaces::inspect(SpaceSelector::id(workspace))
        .send(paths)
        .await?;
    Ok((inspection
        .completion
        .filter(|completion| !completion.cleanup)
        .map(|completion| completion.head))
    .map(String::from))
}

/// The watcher: close `place` of the host named `host` once its workspace
/// says so, ignoring the completion at `kept_at` it began under. One
/// refused for a daemon protocol change continues from the installed binary
/// once an upgrade replaced this one.
pub async fn watch(
    caller: Caller<'_>,
    host: HostName,
    place: Watched,
    kept_at: Option<String>,
) -> Result<i32> {
    let (paths, env) = (caller.paths, caller.env);
    let host = named(host);
    let watches = host
        .watches()
        .with_context(|| format!("{} cannot read places", host.name()))?;
    // The daemon's record of the place, as its environment names it.
    let record = origin_here(host, env)
        .filter(|origin| origin.place.is_some())
        .unwrap_or_else(|| Origin::created(host.name(), place.id.clone()));
    let executable = crate::installed::Executable::current();
    let recorded = RecordedWatch::new((host.name(), env), record.server(), &place, kept_at.clone());
    let lifecycle = || async {
        if let Some(recorded) = &recorded {
            recorded.record(paths).await;
        }
        match workspace_lifecycle(paths, &place.workspace).await {
            Ok(lifecycle) => Ok(Some(lifecycle)),
            Err(error) if error.is::<shoal_protocol::connection::ProtocolMismatch>() => {
                match executable.take_over(installed::arguments::arguments) {
                    Some(failure) => Err(failure),
                    None => Ok(None),
                }
            }
            Err(_) => Ok(None),
        }
    };
    let earlier = EarlierCompletion {
        head: kept_at,
        ended: async || {
            if let Some(recorded) = &recorded {
                recorded.end_exemption(paths).await;
            }
        },
    };
    let known = Cell::new(None);
    // Only a watcher that closes its place through the host, which closes
    // more than the place, as Herdr does a tab, keeps the marker.
    let closing = RefCell::new(None);
    let at_removal = || async {
        if known.get().is_none() {
            known.set(at_removal(paths, &place.workspace, &record).await);
            if known.get() == Some(AtRemoval::Watcher) {
                *closing.borrow_mut() = Some(Marker::record(
                    paths,
                    host.name().as_str(),
                    &place.workspace,
                    &place.id,
                ));
            }
        }
        known.get()
    };
    let close = async || close_place(caller, host, (&place, &record), known.get()).await;
    let mut daemon = DaemonPresence::new(|| shoal_core::daemon_owner::owner(paths).is_some());
    let watched = close_when_due(
        (watches, env),
        &place,
        earlier,
        at_removal,
        lifecycle,
        close,
        || paths.state.exists() && daemon.seen_recently(),
    )
    .await;
    if let Some(recorded) = recorded {
        recorded.forget(paths).await;
    }
    watched?;
    discard_inherited_directive(env);
    Ok(0)
}

/// Who closes the place the daemon knows as `record` once `workspace` is
/// removed, as the daemon says; `None` while it cannot say. A place another
/// workspace or a chat took over is the daemon's to keep: only one it does
/// not know is the watcher's.
async fn at_removal(
    paths: &CommandPaths,
    workspace: &SpaceId,
    record: &Origin,
) -> Option<AtRemoval> {
    match crate::client::places::place_ownership(paths, workspace, record).await {
        Ok(PlaceOwnership::Space | PlaceOwnership::Elsewhere) => Some(AtRemoval::Daemon),
        Ok(PlaceOwnership::Unknown) => Some(AtRemoval::Watcher),
        Err(_) => None,
    }
}

/// Close `place`, which the daemon knows as `record`, through the daemon
/// while it records the place as its workspace's, otherwise through its
/// host as `at_removal` allows. A place another workspace's agent took over
/// since stays open.
async fn close_place(
    caller: Caller<'_>,
    host: &dyn Host,
    (place, record): (&Watched, &Origin),
    at_removal: Option<AtRemoval>,
) -> Result<()> {
    let workspace = &place.workspace;
    let closed = crate::client::places::close_owned_place(caller.paths, workspace, record).await?;
    close_left_to_host((host, caller.env), place, closed, at_removal).await
}

/// Close `place` through its host when the daemon leaves that to the host,
/// as `closed` says. The daemon does when it cannot close the host's
/// places, or keeps no record of a place it left to the watcher. Only a
/// host whose places prove their own ownership closes them.
///
/// A missing record of a place the daemon closes, or has not answered for,
/// means removal closed and forgot it. Closing it through the host would
/// then close more than the place, such as a Herdr tab with the panes the
/// user split off. The host closes it from this process, which inherited
/// `env`.
async fn close_left_to_host(
    (host, env): (&dyn Host, &Environment),
    place: &Watched,
    closed: PlaceClose,
    at_removal: Option<AtRemoval>,
) -> Result<()> {
    match (closed, at_removal) {
        (PlaceClose::HostCloses, _) | (PlaceClose::NotRecorded, Some(AtRemoval::Watcher)) => {
            match host.closes() {
                Some(closes) => closes.close_place(&place.id, env).await,
                None => Ok(()),
            }
        }
        (PlaceClose::NotRecorded, Some(AtRemoval::Daemon) | None)
        | (PlaceClose::Closed | PlaceClose::OwnedElsewhere, _) => Ok(()),
    }
}

/// Close `place` with `close` once `lifecycle` and the host say so,
/// looking again while `watching` holds. At the workspace's removal it
/// closes only a place `at_removal` says the daemon leaves to it, and
/// nothing while the daemon has not said. A missing daemon or a failed query
/// does not prove completion or removal, so `lifecycle` gives `None` then,
/// or the failure that ends the watch. A closed place leaves nothing to
/// close, whatever the daemon reports; a failed host query, like a failed
/// daemon query, proves neither, and neither does the `earlier` completion.
/// The host reads the place from this process, which inherited `env`.
async fn close_when_due<F, R>(
    (host, env): (&dyn Watches, &Environment),
    place: &Watched,
    mut earlier: EarlierCompletion<impl AsyncFn()>,
    mut at_removal: impl FnMut() -> R,
    mut lifecycle: impl FnMut() -> F,
    close: impl AsyncFn() -> Result<()>,
    mut watching: impl FnMut() -> bool,
) -> Result<()>
where
    F: Future<Output = Result<Option<Lifecycle>>>,
    R: Future<Output = Option<AtRemoval>>,
{
    while watching() {
        let at_removal = at_removal().await;
        let lifecycle = match lifecycle().await? {
            Some(lifecycle) if earlier.only_one_in(&lifecycle).await => None,
            lifecycle => lifecycle,
        };
        if lifecycle == Some(Lifecycle::Removed) && at_removal != Some(AtRemoval::Watcher) {
            break;
        }
        let reported = match host.place_state(place, env).await {
            Ok(PlaceState::Gone) => break,
            Ok(PlaceState::Open(agent)) => Some(agent),
            Err(_) => None,
        };
        if let (Some(lifecycle), Some(reported)) = (lifecycle, reported)
            && lifecycle.closes(reported)
        {
            if let Err(error) = close().await {
                eprintln!("warning: {error:#}");
            }
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(())
}

/// How long a watcher waits for a daemon to own its state directory again
/// before it ends and leaves its place open. A restart or an upgrade takes far
/// less; a state directory no daemon serves any more, such as a killed test's,
/// would otherwise keep its watchers forever.
const DAEMON_ABSENCE_LIMIT: Duration = Duration::from_secs(120);

/// Whether a daemon owned the watcher's state directory, as `owned` reads
/// it, within [`DAEMON_ABSENCE_LIMIT`].
struct DaemonPresence<F> {
    owned: F,
    seen: tokio::time::Instant,
}

impl<F: FnMut() -> bool> DaemonPresence<F> {
    fn new(owned: F) -> Self {
        Self {
            owned,
            seen: tokio::time::Instant::now(),
        }
    }

    fn seen_recently(&mut self) -> bool {
        if (self.owned)() {
            self.seen = tokio::time::Instant::now();
        }
        self.seen.elapsed() < DAEMON_ABSENCE_LIMIT
    }
}

/// The kept completion a watch began under, by its HEAD: an agent started in
/// a workspace already done is new work, which that completion does not
/// end. Withdrawing it, or completing again at another HEAD, ends the
/// exemption, which `ended` records so a restarted watcher does not take it
/// up again.
struct EarlierCompletion<E> {
    head: Option<String>,
    ended: E,
}

impl<E: AsyncFn()> EarlierCompletion<E> {
    /// Whether `lifecycle` shows only the completion the watch began under.
    async fn only_one_in(&mut self, lifecycle: &Lifecycle) -> bool {
        let head = match lifecycle {
            Lifecycle::Kept { head, .. } => Some(head.as_str()),
            Lifecycle::Active | Lifecycle::Removed => None,
        };
        if self.head.is_some() && self.head.as_deref() != head {
            self.head = None;
            (self.ended)().await;
        }
        self.head.is_some()
    }
}

/// Remove the shell directive this process inherited in `env` from its
/// place, whose shell is gone or about to go without reaching a prompt.
fn discard_inherited_directive(env: &Environment) {
    if let Some(directive) = env.var_os(env::SHELL_DIRECTIVE) {
        let _ = std::fs::remove_file(directive);
    }
}

/// Kept while a watcher waits to close a place with its workspace, so
/// commands run in that place can tell; the workspace's state goes with its
/// record.
struct Marker(Option<PathBuf>);

impl Marker {
    fn path(paths: &Paths, host: &str, workspace: &SpaceId, place: &str) -> Option<PathBuf> {
        (!place.is_empty() && !place.contains('/')).then(|| {
            paths
                .space_state(workspace)
                .join(format!("closing-{host}-{place}"))
        })
    }

    /// The places of `host` whose watchers keep a marker for `workspace`,
    /// with the tabs Herdr watchers of earlier releases mark by another name.
    fn watched(paths: &Paths, host: &str, workspace: &SpaceId) -> Vec<String> {
        let prefix = format!("closing-{host}-");
        let Ok(entries) = std::fs::read_dir(paths.space_state(workspace)) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|name| {
                let place = name
                    .strip_prefix(&prefix)
                    .or_else(|| name.strip_prefix("closing-tab-"))?;
                Some(place.to_owned())
            })
            .collect()
    }

    /// Best effort: without the record, commands in the place cannot tell.
    fn record(paths: &Paths, host: &str, workspace: &SpaceId, place: &str) -> Self {
        let path = Self::path(paths, host, workspace, place).filter(|path| {
            path.parent()
                .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                && std::fs::write(path, "").is_ok()
        });
        Self(path)
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Whether this process runs in a place that closes once `workspace` is
/// removed: one a watcher closes, or that closing a watched place ends.
pub async fn closes_with(caller: Caller<'_>, workspace: &SpaceId) -> bool {
    for host in hosts() {
        let (Some(here), Some(watches)) = (
            origin_here(host, caller.env).and_then(|origin| origin.place),
            host.watches(),
        ) else {
            continue;
        };
        for place in Marker::watched(caller.paths, host.name().as_str(), workspace) {
            if watches.closing_ends(&place, &here, caller.env).await {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq)]
enum Lifecycle {
    Active,
    /// Done without cleanup at `head`. `running` while a tracked execution
    /// has not resolved, whose agent's hooks last reported `turn`; `stopped`
    /// while an agent or command waits for `shoal resume`.
    Kept {
        head: String,
        running: bool,
        stopped: bool,
        turn: Option<AgentState>,
    },
    Removed,
}

impl Lifecycle {
    /// A kept completion waits for the agent's final response: its tracked
    /// execution resolves, or its turn finishes as its hooks report it, or,
    /// for an agent without them, as the host `reported` it. A stopped agent
    /// keeps the place, which shows why it stopped and where it resumes.
    fn closes(&self, reported: Option<AgentState>) -> bool {
        match self {
            Self::Active | Self::Kept { stopped: true, .. } => false,
            Self::Kept { running, turn, .. } => {
                !running || turn.or(reported) == Some(AgentState::Idle)
            }
            Self::Removed => true,
        }
    }
}

async fn workspace_lifecycle(paths: &CommandPaths, workspace: &SpaceId) -> Result<Lifecycle> {
    match crate::client::workspaces::inspect(SpaceSelector::id(workspace))
        .send(paths)
        .await
    {
        // Completion cleanup keeps the place until removal, after its grace period.
        Ok(Inspection {
            completion: Some(completion),
            executions,
            workspace: record,
            ..
        }) if !completion.cleanup => Ok(Lifecycle::Kept {
            head: completion.head.into(),
            running: !executions.is_empty(),
            stopped: (crate::client::saved::read(paths, SpaceSelector::id(workspace)).await?)
                .is_unfinished(),
            turn: record.space_state.agent.turn(),
        }),
        Ok(_) => Ok(Lifecycle::Active),
        Err(error) => {
            if crate::client::spaces::list(paths, Question::Control)
                .await?
                .into_workspaces()
                .iter()
                .any(|item| item.id == *workspace)
            {
                return Err(error);
            }
            Ok(Lifecycle::Removed)
        }
    }
}

#[cfg(test)]
mod tests;
