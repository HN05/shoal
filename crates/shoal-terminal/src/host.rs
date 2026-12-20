use shoal_ids::space_ids::SpaceId;
use std::{ffi::OsString, path::Path};

use anyhow::Result;
use futures_util::future::BoxFuture;

use super::{Owner, Session};
use crate::{
    env::{self, Environment},
    sessions::{HostName, Origin},
    state::AgentState,
};

/// A terminal host: a multiplexer or terminal app that runs Shoal work beside
/// the caller. Each capability it has is a trait of its own, which it hands
/// out; generic code keeps work a host lacks the capability for in this
/// process, or does it its own way.
pub trait Host: Sync {
    fn name(&self) -> HostName;

    /// Whether this host serves the terminal of the process that inherited
    /// `env`, where config enables it.
    fn serves(&self, env: &Environment) -> bool;

    fn same_server(&self, _place: &Origin, _env: &Environment) -> bool {
        true
    }

    fn ensure_installed(&self, _env: &Environment) -> Result<()> {
        Ok(())
    }

    fn dedicated(&self) -> Option<&dyn Dedicated> {
        None
    }

    fn retry_elsewhere(&self, _error: &anyhow::Error) -> bool {
        true
    }

    fn places(&self) -> Option<&dyn Places> {
        None
    }

    /// How this host reads the places it opened, so a watcher closes them
    /// with their workspace, unless it reads none.
    fn watches(&self) -> Option<&dyn Watches> {
        None
    }

    /// How this host closes the places it opened without the daemon's
    /// record of them, unless only that record closes them.
    fn closes(&self) -> Option<&dyn Closes> {
        None
    }

    fn sessions(&self) -> Option<&dyn Sessions> {
        None
    }

    fn launches_sessions(&self) -> Option<&dyn Attaches> {
        None
    }

    fn attaches(&self, _env: &Environment) -> Option<&dyn Attaches> {
        None
    }

    fn demos(&self) -> Option<&dyn Demos> {
        None
    }

    fn nests(&self) -> Option<&dyn Nests> {
        None
    }

    fn types(&self) -> Option<&dyn Types> {
        None
    }

    /// The label this machine's app for this host reports to each server
    /// it connects to, for a host whose app shows the sessions of servers
    /// on several machines; none without such an app here, which the
    /// process that inherited `env` reaches.
    fn viewer_app<'a>(&'a self, _env: &'a Environment) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

/// The space a start opens a place for, which a dedicated server keeps in a
/// group of its own.
#[derive(Clone, Copy)]
pub struct GroupSpace<'a> {
    pub id: &'a SpaceId,
    pub name: &'a str,
}

/// Where a start on a dedicated server opens: in its space's group, beside
/// `near` while that place is in the group.
#[derive(Clone, Copy)]
pub struct Destination<'a> {
    pub near: Option<&'a Origin>,
    pub space: GroupSpace<'a>,
}

/// A shell in a space's worktree, opened from the user's own group, Home.
pub struct HomeShell<'a> {
    pub space: GroupSpace<'a>,
    pub cwd: &'a Path,
    pub opening: HomeOpening<'a>,
    /// The places recorded for the space, among which a shell to reuse.
    pub recorded: &'a [Origin],
}

#[derive(Clone, Copy)]
pub enum HomeOpening<'a> {
    /// The space's shell already in Home, else a new window there.
    Reuse,
    /// A new window in Home.
    Window,
    /// A split beside the caller's place.
    Split(&'a Origin),
}

/// The place of a Home shell, which Shoal `created` unless it reused one.
pub struct OpenedShell {
    pub place: Origin,
    pub created: bool,
}

pub trait Dedicated: Sync {
    fn state<'a>(&self, origin: &'a Origin) -> Option<&'a Path>;

    fn open_home_shell<'a>(
        &'a self,
        state: &'a Path,
        shell: HomeShell<'a>,
        env: &'a Environment,
        http: &'a shoal_http::LazyClient,
    ) -> BoxFuture<'a, Result<OpenedShell>>;

    fn connect<'a>(
        &'a self,
        state: &'a Path,
        destination: Destination<'a>,
        env: &'a Environment,
        http: &'a shoal_http::LazyClient,
    ) -> BoxFuture<'a, Result<Origin>>;
}

/// A host that opens places, such as tabs, windows or sessions, beside the
/// caller and runs Shoal work there. Generic code starts work through it only
/// where config lets the host open places; what a place this process runs in
/// tells, it reads whatever config says.
pub trait Places: Sync {
    /// Run `start` in a new place, returning the place: one of its own in
    /// the group of `start`'s origin, or splitting the place `start` names.
    /// A focused place becomes the host's current one; generic code shows
    /// it to a terminal the host does not serve.
    fn open<'a>(&'a self, start: &'a Start<'a>) -> BoxFuture<'a, Result<Origin>>;

    fn background_places(&self) -> &'static str;

    /// Where a background start of `name` runs and how to reach it, as the
    /// words after the verb that reports it, such as `in a background tmux
    /// window`.
    fn background_place(&self, name: &str) -> String;

    /// The place the process that inherited `env` runs in, under the one
    /// ID [`Watches`] and [`Closes`] name it by, with what a later start
    /// needs to open a place beside it.
    fn origin(&self, _env: &Environment) -> Option<Origin> {
        None
    }

    fn in_group(&self, origin: &Origin) -> bool {
        origin.group.is_some()
    }

    /// Whether `place`, one Shoal created, may hold an agent's session. A
    /// shell the user opened holds none, so no attach or listing offers it.
    fn holds_agents(&self, _place: &Origin) -> bool {
        true
    }

    /// The variables that name this host's place for a process in it, which
    /// a place another host opens must not inherit.
    fn place_variables(&self) -> &'static [&'static str] {
        &[]
    }

    /// The variables that choose which server of this host, and which of its
    /// programs, a process reaches, which a start the daemon runs later for
    /// this process keeps.
    fn server_variables(&self) -> &'static [&'static str] {
        &[]
    }

    /// The group labelled `label` on the server of `near`, or the one the
    /// process that inherited `env` reaches, created at `cwd` when there is
    /// none; `None` for a host without groups.
    fn group<'a>(
        &'a self,
        _near: Option<&'a Origin>,
        _label: &'a str,
        _cwd: &'a Path,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<Option<Origin>>> {
        Box::pin(async { Ok(None) })
    }

    /// Run `argv` with `env` in `place`, an earlier place of this host, when
    /// it is idle, for the state directory `state`, from the process that
    /// inherited `inherited`. Returns whether it ran; a host whose places
    /// end with their work never does.
    fn run_in_place<'a>(
        &'a self,
        _state: &'a Path,
        _place: &'a Origin,
        _argv: &'a [OsString],
        _env: &'a [(&'a str, String)],
        _inherited: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    /// Mark `place`, the place this process runs in, which inherited `env`,
    /// for the state directory `state`, as one that waits at a shell for
    /// [`Self::run_in_place`] once this process ends, for a host whose places
    /// end with their work. Returns whether it did; this process then leaves
    /// a shell there.
    fn await_rerun<'a>(
        &'a self,
        _state: &'a Path,
        _place: &'a Origin,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    /// How the user looks at `place`, one this host opened whose start never
    /// ran its command, with the last lines it shows; none for a host that
    /// cannot read its places.
    fn stalled_start<'a>(&'a self, _place: &'a Origin) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }

    /// Bring `place`, one this host opened, called `name`, before the user
    /// of the terminal of the process that inherited `env`: where the
    /// terminal shows this host, by focusing it; otherwise by attaching the
    /// terminal to it until the user leaves it, or by showing it where the
    /// host shows its places.
    fn show<'a>(
        &'a self,
        place: &'a Origin,
        name: &'a str,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>>;

    /// Bring `place`, one this host opened, called `name`, before a user on
    /// another machine, whose terminal is the one Shoal made here for this
    /// process: by default as [`Self::show`] shows it to a terminal this
    /// host does not serve, attaching that terminal to it.
    fn show_elsewhere<'a>(
        &'a self,
        place: &'a Origin,
        name: &'a str,
        viewer: &'a Elsewhere<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        self.show(place, name, viewer.env)
    }

    fn names_places(&self) -> bool {
        false
    }

    /// Show `label` as the name of `place`, one this host opened, on the
    /// server it records, where its places show names; with `expected`,
    /// only while it still shows that. A place that is gone, or shows
    /// another name, keeps it.
    fn rename_place<'a>(
        &'a self,
        _place: &'a Origin,
        _expected: Option<&'a str>,
        _label: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn places_keep_shells(&self) -> bool {
        true
    }

    fn opens_beside_own(&self) -> bool {
        true
    }
}

pub struct Elsewhere<'a> {
    pub machine: &'a str,
    pub app: Option<&'a str>,
    /// The environment of the process that shows the place, whose terminal
    /// is the one Shoal made here for the user.
    pub env: &'a Environment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceState {
    Gone,
    Open(Option<AgentState>),
}

/// A place a watcher closes: the workspace it hosts, and what told it apart
/// from a later place under the same ID when the watch began.
pub struct Watched {
    pub id: String,
    pub workspace: SpaceId,
    pub instance: Option<String>,
}

pub trait Watches: Sync {
    fn place_state<'a>(
        &'a self,
        place: &'a Watched,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<PlaceState>>;

    /// What tells `place` apart from a later place under the same ID, for a
    /// host that reuses IDs, as the process that inherited `env` reads it.
    fn place_instance<'a>(
        &'a self,
        _place: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn closing_ends<'a>(
        &'a self,
        place: &'a str,
        here: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move { place == here })
    }

    /// Whether the user closed `place` for good, as the hangup of the
    /// process in it that inherited `env` shows: its server still runs and
    /// no longer holds it. A host that cannot tell a close from a lost
    /// server answers no.
    fn closed<'a>(&'a self, _place: &'a Origin, _env: &'a Environment) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
}

/// A host whose places carry their own ownership, so Shoal closes one the
/// daemon keeps no record of or cannot close. A host without it has only the
/// record, and its places without one stay open.
pub trait Closes: Sync {
    fn close_place<'a>(&'a self, place: &'a str, env: &'a Environment)
    -> BoxFuture<'a, Result<()>>;
}

/// A host that keeps agents in sessions of its own, which `shoal attach`
/// finds where the daemon recorded them and shows as [`Places::show`] does.
pub trait Sessions: Sync {
    fn session_at<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>>;

    /// The session open at each of `places`, in order, for a host that reads
    /// them all at once more cheaply than one at a time.
    fn sessions_at<'a>(
        &'a self,
        places: &'a [&'a Origin],
    ) -> BoxFuture<'a, Result<Vec<Option<Session>>>> {
        Box::pin(async move {
            let mut found = Vec::with_capacity(places.len());
            for place in places {
                found.push(self.session_at(place).await?);
            }
            Ok(found)
        })
    }

    /// Whether `session`, which this host attached this terminal to, still
    /// runs after the terminal left it. A host that shows its sessions
    /// elsewhere never attaches the terminal.
    fn left_running<'a>(&'a self, _session: &'a str) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    /// Whether the session at `place`, called `session`, still runs after
    /// this host showed it in the terminal of the process that inherited
    /// `env`, for a host whose way of showing a place depends on that
    /// terminal. Others answer as [`Self::left_running`] does.
    fn left_running_at<'a>(
        &'a self,
        _place: &'a Origin,
        session: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<bool>> {
        self.left_running(session)
    }

    /// Mark the session the process that inherited `env` runs in, when it
    /// runs in one, as `owner`'s, so cleanup closes it with `owner` rather
    /// than with the owner it was created for.
    fn label_current<'a>(
        &'a self,
        _state: &'a Path,
        _owner: Owner<'a>,
        _env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// A host that runs agents and chats launched here in new sessions of its
/// own this terminal attaches to, which their wrapper can type prompts into;
/// a focused addition stays here to start its agent so.
pub trait Attaches: Sessions {
    fn run_agent<'a>(
        &'a self,
        start: &'a Start<'a>,
        owner: Owner<'a>,
        agent: &'a crate::agent::Agent,
    ) -> BoxFuture<'a, Result<String>>;

    fn launcher_program(&self) -> &'static str;
}

pub trait Types: Sync {
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>>;
}

pub trait Demos: Sync {
    fn start_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Origin>>;

    fn demo_screen<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<String>>;
}

/// A host whose sessions run attached in places of other hosts, nested
/// there, so any terminal attaches to the work they run.
pub trait Nests: Sync {
    fn nest_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Nested>>;
}

pub struct Nested {
    pub session: Origin,
    pub command: Vec<OsString>,
}

/// Variables a demo's worker must not inherit from the agent that starts it:
/// the agent's execution marker would make the agent's exit stop the demo.
pub(crate) const NOT_INHERITED_BY_DEMOS: &[&str] = &[env::EXECUTION_ID];

pub type DemoWorker<'a> = dyn Fn(&Origin) -> Result<Vec<OsString>> + Send + Sync + 'a;

/// Work a host starts in a new place, which generic code describes in full,
/// so the host only carries it out.
pub struct Start<'a> {
    pub state: &'a Path,
    pub origin: Option<&'a Origin>,
    pub cwd: &'a Path,
    pub label: &'a str,
    pub focus: bool,
    pub split: Option<&'a str>,
    pub argv: &'a [OsString],
    /// Variables the command needs from this process, since the place may
    /// start in an environment of its own.
    pub env: &'a [(&'a str, String)],
    /// The host of the place this process runs in, where the new session
    /// runs nested, attached in that place, keeping its variables; `None`
    /// for a session or place of its own.
    pub nested_in: Option<HostName>,
    pub inherited: &'a Environment,
}

pub struct Demo<'a> {
    pub launch: &'a str,
    pub state: &'a Path,
    pub origin: Option<&'a Origin>,
    pub workspace: &'a SpaceId,
    pub cwd: &'a Path,
    pub label: &'a str,
    pub env: &'a [(&'a str, String)],
    pub worker: &'a DemoWorker<'a>,
    pub inherited: &'a Environment,
}
