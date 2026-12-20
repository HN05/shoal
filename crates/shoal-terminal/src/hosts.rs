use std::io::IsTerminal;

use super::{
    herdr,
    host::{Attaches, Host, Places},
    rex, tmux, zellij, zmx,
};
use shoal_protocol::launches::placing::Terminal;

use crate::{
    config::Effective,
    env::Environment,
    sessions::{HostName, Origin},
};

/// Hosts in the order they claim a terminal, which is [`HostName`]'s; a
/// terminal none of them serves goes to the default host.
fn registered() -> impl Iterator<Item = Registered> {
    HostName::ALL.iter().copied().filter_map(registration)
}

fn registration(name: HostName) -> Option<Registered> {
    Some(match name {
        HostName::Herdr => Registered {
            host: &herdr::Herdr,
            options: |settings| herdr::options(&settings.terminal.herdr),
        },
        HostName::Rex => Registered {
            host: &rex::Rex,
            options: |settings| rex::options(&settings.terminal.rex),
        },
        HostName::Zmx => Registered {
            host: &zmx::Zmx,
            options: |_| Options::DEFAULT,
        },
        HostName::Tmux => Registered {
            host: &tmux::Tmux,
            options: |settings| {
                tmux::options(&settings.terminal.tmux, settings.terminal.default_host)
            },
        },
        HostName::Zellij => Registered {
            host: &zellij::Zellij,
            options: |settings| {
                zellij::options(&settings.terminal.zellij, settings.terminal.default_host)
            },
        },
        HostName::Terminal => return None,
    })
}

struct Registered {
    host: &'static dyn Host,
    options: fn(&Effective) -> Options,
}

pub fn hosts() -> impl Iterator<Item = &'static dyn Host> {
    registered().map(|registered| registered.host)
}

pub fn installed_hosts(env: &Environment) -> Vec<HostName> {
    hosts()
        .filter(|host| host.ensure_installed(env).is_ok())
        .map(Host::name)
        .collect()
}

pub struct Options {
    pub enabled: bool,
    pub(crate) opens_places: bool,
    pub(crate) opens_splits: bool,
    pub name_template: Option<String>,
    pub group_template: Option<String>,
    pub(crate) close_when_done: Option<bool>,
    pub(crate) nested_zmx: Option<bool>,
}

impl Options {
    const DEFAULT: Self = Self {
        enabled: true,
        opens_places: true,
        opens_splits: false,
        name_template: None,
        group_template: None,
        close_when_done: None,
        nested_zmx: None,
    };
}

pub struct Configured {
    pub host: &'static dyn Host,
    pub options: Options,
    pub closes_when_done: bool,
    pub(crate) nests_sessions: bool,
    pub(crate) dedicated: Option<&'static dyn super::Dedicated>,
}

impl Configured {
    fn new(host: &'static dyn Host, options: Options, settings: &Effective) -> Self {
        let closes_when_done = options
            .close_when_done
            .unwrap_or(settings.terminal.close_when_done);
        let nests_sessions = options.nested_zmx.unwrap_or(settings.terminal.nested_zmx);
        Self {
            host,
            options,
            closes_when_done,
            nests_sessions,
            dedicated: host
                .dedicated()
                .filter(|_| settings.terminal.default_host == host.name()),
        }
    }

    pub(crate) fn dedicated_for(&self, near: Option<&Origin>) -> Option<&dyn super::Dedicated> {
        self.dedicated.or_else(|| {
            let server = self.host.dedicated()?;
            server.state(near?)?;
            Some(server)
        })
    }

    /// Where `space`'s start from `origin` opens: beside it, unless a
    /// dedicated server keeps the space's places elsewhere. None for a
    /// dedicated server of another state directory.
    pub async fn launch_origin(
        &self,
        state: &std::path::Path,
        origin: &Origin,
        space: super::GroupSpace<'_>,
        env: &Environment,
        http: &shoal_http::LazyClient,
    ) -> anyhow::Result<Option<Origin>> {
        let Some(server) = self.dedicated_for(Some(origin)) else {
            return Ok(Some(origin.clone()));
        };
        if server.state(origin) != Some(state) {
            return Ok(None);
        }
        let destination = super::Destination {
            near: Some(origin),
            space,
        };
        server
            .connect(state, destination, env, http)
            .await
            .map(Some)
    }

    pub fn all(settings: &Effective) -> impl Iterator<Item = Self> + '_ {
        registered()
            .map(|registered| Self::new(registered.host, (registered.options)(settings), settings))
    }

    pub fn named(settings: &Effective, name: HostName) -> Self {
        Self::all(settings)
            .find(|host| host.host.name() == name)
            .unwrap_or_else(|| Self::plain(settings))
    }

    pub(crate) fn default_host(settings: &Effective) -> Option<Self> {
        Self::all(settings)
            .find(|host| host.host.name() == settings.terminal.default_host && host.options.enabled)
    }

    /// Open `shell` from Home on the dedicated server of `state` that the
    /// default host under `settings` runs, none when it runs none.
    pub async fn open_home_shell(
        settings: &Effective,
        state: &std::path::Path,
        shell: super::HomeShell<'_>,
        env: &Environment,
        http: &shoal_http::LazyClient,
    ) -> anyhow::Result<Option<super::OpenedShell>> {
        let Some(server) = Self::default_host(settings).and_then(|host| host.dedicated) else {
            return Ok(None);
        };
        server
            .open_home_shell(state, shell, env, http)
            .await
            .map(Some)
    }

    pub fn plain(settings: &Effective) -> Self {
        let options = Options {
            opens_places: false,
            ..Options::DEFAULT
        };
        Self::new(&Plain, options, settings)
    }

    /// The host whose sessions agents and demos run in, attached in this
    /// host's places, where config asks for that: zmx, for a host that runs
    /// work in places of its own.
    pub fn nesting(&self) -> Option<&'static dyn Host> {
        let nesting = &zmx::Zmx;
        let nests = self.nests_sessions
            && self.host.places().is_some()
            && self.host.name() != nesting.name();
        nests.then_some(nesting)
    }

    /// The host that runs agents launched here, by the process that
    /// inherited `env`, in sessions its terminal attaches to: this one where
    /// it does, or, in a place of its own it serves, the host it nests
    /// sessions of in its places.
    pub fn session_host(&self, env: &Environment) -> Option<&'static dyn Host> {
        self.session_hosts(env)
            .find(|host| host.attaches(env).is_some())
    }

    fn session_hosts(&self, env: &Environment) -> impl Iterator<Item = &'static dyn Host> {
        self.session_hosts_where(self.serves(env))
    }

    fn session_hosts_where(&self, serves: bool) -> impl Iterator<Item = &'static dyn Host> {
        let nesting = self.nesting().filter(|_| serves);
        std::iter::once(self.host).chain(nesting)
    }

    /// Whether the host serves the terminal the process that inherited `env`
    /// runs in. The host of a session nested in another host's place does
    /// not: that place's host serves it.
    pub fn serves(&self, env: &Environment) -> bool {
        self.options.enabled
            && self.host.serves(env)
            && super::here::nested_host(env) != Some(self.host.name())
    }

    /// The host as it serves a place of its own: one that opens no places
    /// beside its own keeps starts there in place.
    fn serving(mut self) -> Self {
        if self
            .host
            .places()
            .is_some_and(|places| !places.opens_beside_own())
        {
            self.options.opens_places = false;
        }
        self
    }

    /// Whether a queued start from `origin`, the place that queued it, joins
    /// its group here: a place of this host in a group, such as a Herdr tab
    /// in its workspace. A start queued from a place in no group, such as a
    /// zmx session, goes to the default host.
    pub(crate) fn takes_queued(&self, origin: &Origin) -> bool {
        self.options.enabled
            && origin.host == self.host.name()
            && self.places().is_some_and(|places| places.in_group(origin))
    }

    pub fn places(&self) -> Option<&'static dyn Places> {
        self.options
            .opens_places
            .then(|| self.host.places())
            .flatten()
    }

    /// Where a start from this terminal goes in `origin`, the place it runs
    /// in or the group it joins: splitting that place where config asks for
    /// splits and there is one, otherwise in a place of its own.
    pub fn beside<'a>(&self, origin: Option<&'a Origin>) -> Beside<'a> {
        Beside {
            origin,
            split: origin
                .and_then(|origin| origin.place.as_deref())
                .filter(|_| self.options.opens_splits),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Beside<'a> {
    pub origin: Option<&'a Origin>,
    pub split: Option<&'a str>,
}

impl<'a> Beside<'a> {
    pub fn opening(origin: Option<&'a Origin>) -> Self {
        Self {
            origin,
            split: None,
        }
    }
}

struct Plain;

impl Host for Plain {
    fn name(&self) -> HostName {
        HostName::Terminal
    }

    fn serves(&self, _env: &Environment) -> bool {
        true
    }
}

/// The host serving the terminal of the process that inherited `env` under
/// `settings`. A terminal no host serves goes to the default host, and a
/// process without a terminal, or whose default host config turns off, runs
/// in place.
pub fn current(settings: &Effective, env: &Environment) -> Configured {
    current_for(settings, &serving_hosts(env), on_terminal())
}

pub fn current_for(settings: &Effective, serving: &[HostName], on_terminal: bool) -> Configured {
    let serves = |host: &Configured| host.options.enabled && serving.contains(&host.host.name());
    match Configured::all(settings).find(serves) {
        Some(host) => host.serving(),
        None if on_terminal => {
            Configured::default_host(settings).unwrap_or_else(|| Configured::plain(settings))
        }
        None => Configured::plain(settings),
    }
}

pub fn serving_hosts(env: &Environment) -> Vec<HostName> {
    let nested = super::here::nested_host(env);
    hosts()
        .filter(|host| host.serves(env) && nested != Some(host.name()))
        .map(Host::name)
        .collect()
}

pub fn keeps_agents_in_sessions(settings: &Effective, env: &Environment) -> bool {
    current(settings, env).session_host(env).is_some()
}

/// The program of the session host that keeps the agents the process that
/// inherited `env` starts under `settings`.
pub fn launcher_program(settings: &Effective, env: &Environment) -> Option<&'static str> {
    let terminal = Terminal {
        shows: on_terminal(),
        hosts: serving_hosts(env),
        attaching: attaching_hosts(env),
        ..Terminal::default()
    };
    launcher_program_for(settings, &terminal)
}

pub fn launcher_program_for(settings: &Effective, terminal: &Terminal) -> Option<&'static str> {
    let host = current_for(settings, &terminal.hosts, terminal.shows);
    let serves = terminal.hosts.contains(&host.host.name());
    host.session_hosts_where(serves)
        .find(|host| terminal.attaching.contains(&host.name()))
        .and_then(Host::launches_sessions)
        .map(Attaches::launcher_program)
}

pub fn attaching_hosts(env: &Environment) -> Vec<HostName> {
    hosts()
        .filter(|host| host.attaches(env).is_some())
        .map(Host::name)
        .collect()
}

fn on_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// The variables naming places of hosts other than `host`, which a place
/// `host` opens must drop: Shoal there would take the caller's place for its
/// own, and record or close it. So must the mark of a nested session, which
/// the new place is not, and the marks of the space whose process
/// opens it, since what runs there marks its own space, and processes that
/// kept the opener's would count as the opener's, which its stop would end,
/// and its scope token, which a shell left in the place would keep.
pub(super) fn foreign_place_variables(host: HostName) -> Vec<&'static str> {
    use crate::env::{EXECUTION_ID, NESTED_SESSION, SCOPE_TOKEN, SPACE};
    let marks = [SPACE, EXECUTION_ID, SCOPE_TOKEN, NESTED_SESSION];
    hosts()
        .filter(|other| other.name() != host)
        .filter_map(Host::places)
        .flat_map(|other| other.place_variables().iter().copied())
        .chain(marks)
        .collect()
}

/// The variables a session of `host`, nested in a place of `outer`, drops:
/// those [`foreign_place_variables`] names but the ones naming `outer`'s
/// place, which Shoal in the session takes for its own.
pub(super) fn nested_session_variables(host: HostName, outer: HostName) -> Vec<&'static str> {
    let kept = named(outer)
        .places()
        .map_or(&[][..], Places::place_variables);
    foreign_place_variables(host)
        .into_iter()
        .filter(|variable| !kept.contains(variable))
        .collect()
}

pub(crate) fn enabled_host(settings: &Effective, name: HostName) -> Option<&'static dyn Host> {
    Configured::all(settings)
        .find(|host| host.options.enabled && host.host.name() == name)
        .map(|host| host.host)
}

pub fn names_places(host: &dyn Host) -> bool {
    host.places().is_some_and(Places::names_places)
}

pub fn background_place(place: &Origin, name: &str) -> Option<String> {
    named(place.host)
        .places()
        .map(|places| places.background_place(name))
}

pub fn named(name: HostName) -> &'static dyn Host {
    hosts().find(|host| host.name() == name).unwrap_or(&Plain)
}

#[cfg(test)]
mod tests;
