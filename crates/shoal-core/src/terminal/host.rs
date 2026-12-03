//! What a terminal host does, and the work generic code hands it.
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
    /// The name records, sessions and messages use.
    fn name(&self) -> HostName;

    /// Whether this host serves the terminal of the process that inherited
    /// `env`, where config enables it.
    fn serves(&self, env: &Environment) -> bool;

    /// Refuse when the process that inherited `env` cannot reach this host.
    fn ensure_installed(&self, _env: &Environment) -> Result<()> {
        Ok(())
    }

    /// How this host opens places beside the caller and runs work there,
    /// unless it opens none.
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

    /// The agent sessions this host keeps, unless it keeps none.
    fn sessions(&self) -> Option<&dyn Sessions> {
        None
    }

    /// How this host runs agents and chats in new sessions a terminal
    /// attaches to, unless it runs none so.
    fn launches_sessions(&self) -> Option<&dyn Attaches> {
        None
    }

    /// [`Self::launches_sessions`], unless the terminal of the process
    /// that inherited `env` attaches none.
    fn attaches(&self, _env: &Environment) -> Option<&dyn Attaches> {
        None
    }

    /// The demos this host keeps, unless it keeps none.
    fn demos(&self) -> Option<&dyn Demos> {
        None
    }

    /// How this host runs demos in sessions nested in other hosts' places,
    /// unless it nests none.
    fn nests(&self) -> Option<&dyn Nests> {
        None
    }

    /// How this host types into the places it records, unless it types
    /// into none.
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

    /// What several background starts run in.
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

    /// Whether `origin`, a place or group of this host, is in a group a
    /// queued start from it joins.
    fn in_group(&self, origin: &Origin) -> bool {
        origin.group.is_some()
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

    /// Whether the places this host opens show a name.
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

    /// Whether a place this host opens for an addition keeps a shell that
    /// enters the workspace afterwards.
    fn places_keep_shells(&self) -> bool {
        true
    }

    /// Whether a start from a place of this host opens another place beside
    /// it; otherwise the start runs in place there.
    fn opens_beside_own(&self) -> bool {
        true
    }
}

/// The user on another machine a place is shown to, as a host reads them.
pub struct Elsewhere<'a> {
    /// The machine the place runs on, this one.
    pub machine: &'a str,
    /// The label the user's app for this host reports, which
    /// [`Host::viewer_app`] read on the user's machine.
    pub app: Option<&'a str>,
    /// The environment of the process that shows the place, whose terminal
    /// is the one Shoal made here for the user.
    pub env: &'a Environment,
}

/// What a host shows of a place it opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceState {
    /// The host reports the place gone, or hosting something else.
    Gone,
    /// The place is open, with its agent's turn state when the host reads one.
    Open(Option<AgentState>),
}

/// A place a watcher closes: the workspace it hosts, and what told it apart
/// from a later place under the same ID when the watch began.
pub struct Watched {
    pub id: String,
    pub workspace: SpaceId,
    pub instance: Option<String>,
}

/// A host that reads the places it opened for workspaces, so a watcher
/// closes each once its workspace is done.
pub trait Watches: Sync {
    /// Whether the watched `place` is still open, and its agent's turn as
    /// this host reads it from the process that inherited `env`.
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

    /// Whether closing `place`, one this host's watcher closes, ends `here`,
    /// the place the process that inherited `env` runs in.
    fn closing_ends<'a>(
        &'a self,
        place: &'a str,
        here: &'a str,
        _env: &'a Environment,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move { place == here })
    }
}

/// A host whose places carry their own ownership, so Shoal closes one the
/// daemon keeps no record of or cannot close. A host without it has only the
/// record, and its places without one stay open.
pub trait Closes: Sync {
    /// Close `place`, one this host opened for a workspace, where the daemon
    /// leaves that to the host, from the process that inherited `env`.
    fn close_place<'a>(&'a self, place: &'a str, env: &'a Environment)
    -> BoxFuture<'a, Result<()>>;
}

/// A host that keeps agents in sessions of its own, which `shoal attach`
/// finds where the daemon recorded them and shows as [`Places::show`] does.
pub trait Sessions: Sync {
    /// The session at `place`, where an agent or chat was recorded running,
    /// while it is open.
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
    /// Run `start`, a tracked agent `agent` of `owner`, in a new session and
    /// attach this terminal to it, returning the session once the terminal
    /// left it.
    fn run_agent<'a>(
        &'a self,
        start: &'a Start<'a>,
        owner: Owner<'a>,
        agent: &'a crate::agent::Agent,
    ) -> BoxFuture<'a, Result<String>>;

    /// The program an agent launch here needs besides the agent's own.
    fn launcher_program(&self) -> &'static str;
}

/// A host that types into the places it records, such as a demo's or the
/// place an agent runs in, for a process anywhere on its server.
pub trait Types: Sync {
    /// Type `keys` into `place` as they are, control characters included.
    fn send_keys<'a>(&'a self, place: &'a Origin, keys: &'a str) -> BoxFuture<'a, Result<()>>;
}

/// A host that keeps demos in places of its own, which the user opens as
/// [`Places::show`] shows a place and reads, and types into as [`Types`]
/// does.
pub trait Demos: Sync {
    /// Start `demo` in a new background place of this host, returning the
    /// place.
    fn start_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Origin>>;

    /// What the demo at `place` shows, oldest line first.
    fn demo_screen<'a>(&'a self, place: &'a Origin) -> BoxFuture<'a, Result<String>>;
}

/// A host whose sessions run attached in places of other hosts, nested
/// there, so any terminal attaches to the work they run.
pub trait Nests: Sync {
    /// A new session of this host for `demo`, which another host starts in
    /// a place of its own, and the command that, run in that place, runs
    /// the demo's worker in the session attached there.
    fn nest_demo<'a>(&'a self, demo: &'a Demo<'a>) -> BoxFuture<'a, Result<Nested>>;
}

/// A session nested in another host's place, as [`Nests`] prepares it.
pub struct Nested {
    /// The session, which the place's record nests.
    pub session: Origin,
    /// The command that runs the session in the place, before the argv the
    /// session runs.
    pub command: Vec<OsString>,
}

/// Variables a demo's worker must not inherit from the agent that starts it:
/// the agent's execution marker would make the agent's exit stop the demo.
pub(crate) const NOT_INHERITED_BY_DEMOS: &[&str] = &[env::EXECUTION_ID];

/// The demo worker's argv for the place it runs in.
pub type DemoWorker<'a> = dyn Fn(&Origin) -> Result<Vec<OsString>> + Send + Sync + 'a;

/// Work a host starts in a new place, which generic code describes in full,
/// so the host only carries it out.
pub struct Start<'a> {
    /// The daemon state directory that owns the place.
    pub state: &'a Path,
    /// The place the start comes from, whose group the new place joins.
    pub origin: Option<&'a Origin>,
    pub cwd: &'a Path,
    /// What the place is called: a tab's label, a session's name.
    pub label: &'a str,
    /// Whether the place takes the caller's terminal.
    pub focus: bool,
    /// The caller's place, which the new place splits; `None` opens a place
    /// of its own.
    pub split: Option<&'a str>,
    pub argv: &'a [OsString],
    /// Variables the command needs from this process, since the place may
    /// start in an environment of its own.
    pub env: &'a [(&'a str, String)],
    /// The host of the place this process runs in, where the new session
    /// runs nested, attached in that place, keeping its variables; `None`
    /// for a session or place of its own.
    pub nested_in: Option<HostName>,
    /// The environment the process that starts it inherited.
    pub inherited: &'a Environment,
}

/// A demo a host starts in a new background place, as [`Start`] describes
/// other work; its command depends on the place's handle.
pub struct Demo<'a> {
    pub launch: &'a str,
    pub state: &'a Path,
    pub origin: Option<&'a Origin>,
    pub workspace: &'a SpaceId,
    pub cwd: &'a Path,
    pub label: &'a str,
    pub env: &'a [(&'a str, String)],
    pub worker: &'a DemoWorker<'a>,
    /// The environment the process that starts it inherited.
    pub inherited: &'a Environment,
}
