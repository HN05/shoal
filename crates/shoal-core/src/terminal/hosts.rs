//! The terminal hosts Shoal knows, in the order they claim a terminal, and
//! how config sets each up: which one serves this terminal, which one is the
//! default, and where a new place goes beside the caller.
use std::io::IsTerminal;

use super::{
    herdr,
    host::{Attaches, Host, Places},
    rex, tmux, zellij, zmx,
};
use shoal_protocol::launches::placing::Terminal;

use crate::{
    config::Effective,
    sessions::{HostName, Origin},
};

/// Hosts in the order they claim a terminal, which is [`HostName`]'s; a
/// terminal none of them serves goes to the default host.
fn registered() -> impl Iterator<Item = Registered> {
    HostName::ALL.iter().copied().filter_map(registration)
}

/// The host named `name` with the options its own config section gives;
/// none for the plain terminal.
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

/// A host with the options `settings` give it.
struct Registered {
    host: &'static dyn Host,
    options: fn(&Effective) -> Options,
}

/// Every host, for what it does whatever config says.
pub fn hosts() -> impl Iterator<Item = &'static dyn Host> {
    registered().map(|registered| registered.host)
}

/// The hosts whose programs this process finds.
pub fn installed_hosts() -> Vec<HostName> {
    hosts()
        .filter(|host| host.ensure_installed().is_ok())
        .map(Host::name)
        .collect()
}

/// What config sets for a host, from the section of its own it may have.
pub struct Options {
    /// Whether the host serves the terminals it runs in.
    pub enabled: bool,
    /// Whether it opens places, such as tabs, beside the caller.
    pub(crate) opens_places: bool,
    /// Whether a place it opens from the caller's place splits that place
    /// instead.
    pub(crate) opens_splits: bool,
    /// The template for the names of the places it opens, in place of the
    /// default.
    pub name_template: Option<String>,
    /// The template for the name of the group it opens places in when it
    /// has none from the caller, for a host that keeps groups.
    pub group_template: Option<String>,
    /// Whether the places it opens for a workspace close once it is done,
    /// over the top-level `close_when_done`.
    pub(crate) close_when_done: Option<bool>,
    /// Whether agents and demos it runs in its places run in zmx sessions
    /// attached there, over the top-level `nested_zmx`.
    pub(crate) nested_zmx: Option<bool>,
}

impl Options {
    /// A host without a section: config only sets what all hosts share.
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

/// A host as `settings` set it up.
pub struct Configured {
    pub host: &'static dyn Host,
    pub options: Options,
    /// Whether the places it opens for a workspace close once it is done.
    pub closes_when_done: bool,
    /// Whether agents and demos it runs in its places run in zmx sessions
    /// attached there.
    pub(crate) nests_sessions: bool,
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
        }
    }

    /// Every host as `settings` set it up, in the order they claim a terminal.
    pub fn all(settings: &Effective) -> impl Iterator<Item = Self> + '_ {
        registered()
            .map(|registered| Self::new(registered.host, (registered.options)(settings), settings))
    }

    /// The host named `name`, or the plain terminal.
    pub fn named(settings: &Effective, name: HostName) -> Self {
        Self::all(settings)
            .find(|host| host.host.name() == name)
            .unwrap_or_else(|| Self::plain(settings))
    }

    /// The host `default_host` names for a terminal no host serves, unless
    /// config turns it off.
    pub(crate) fn default_host(settings: &Effective) -> Option<Self> {
        Self::all(settings)
            .find(|host| host.host.name() == settings.terminal.default_host && host.options.enabled)
    }

    /// The plain terminal, which every terminal falls back to.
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

    /// The host that runs agents launched here in sessions this terminal
    /// attaches to: this one where it does, or, in a place of its own it
    /// serves, the host it nests sessions of in its places.
    pub fn session_host(&self) -> Option<&'static dyn Host> {
        self.session_hosts().find(|host| host.attaches().is_some())
    }

    /// The hosts that may run agents launched here in sessions, in order:
    /// this one, then, in a place of its own it serves, the host it
    /// nests sessions of there.
    fn session_hosts(&self) -> impl Iterator<Item = &'static dyn Host> {
        self.session_hosts_where(self.serves())
    }

    /// [`Self::session_hosts`] where the host `serves` the terminal or not.
    fn session_hosts_where(&self, serves: bool) -> impl Iterator<Item = &'static dyn Host> {
        let nesting = self.nesting().filter(|_| serves);
        std::iter::once(self.host).chain(nesting)
    }

    /// Whether the host serves the terminal this process runs in. The host
    /// of a session nested in another host's place does not: that place's
    /// host serves it.
    pub fn serves(&self) -> bool {
        self.options.enabled
            && self.host.serves()
            && super::here::nested_host() != Some(self.host.name())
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

    /// How the host opens places, where config lets it.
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

/// Where a new place goes: into `origin`'s group, splitting `split` when
/// set.
#[derive(Clone, Copy)]
pub struct Beside<'a> {
    pub origin: Option<&'a Origin>,
    pub split: Option<&'a str>,
}

impl<'a> Beside<'a> {
    /// A place of its own in `origin`'s group, as a start without the
    /// caller's place opens.
    pub fn opening(origin: Option<&'a Origin>) -> Self {
        Self {
            origin,
            split: None,
        }
    }
}

/// A terminal no host serves: everything runs in place.
struct Plain;

impl Host for Plain {
    fn name(&self) -> HostName {
        HostName::Terminal
    }

    fn serves(&self) -> bool {
        true
    }
}

/// The host serving this terminal under `settings`. A terminal no host
/// serves goes to the default host, and a process without a terminal, or
/// whose default host config turns off, runs in place.
pub fn current(settings: &Effective) -> Configured {
    current_for(settings, &serving_hosts(), on_terminal())
}

/// [`current`] for a terminal whose environment `serving` hosts serve, in
/// the order they claim it, and whose stdin and stdout are `on_terminal`,
/// as the process it runs reports them.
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

/// The hosts whose environment serves this process's terminal, in the
/// order they claim it. The host of a session nested in another host's
/// place does not: that place's host serves it.
pub fn serving_hosts() -> Vec<HostName> {
    let nested = super::here::nested_host();
    hosts()
        .filter(|host| host.serves() && nested != Some(host.name()))
        .map(Host::name)
        .collect()
}

/// Whether an agent launched here runs in a session this terminal attaches
/// to, leaving the caller's shell where it was once the terminal detaches.
pub fn keeps_agents_in_sessions(settings: &Effective) -> bool {
    current(settings).session_host().is_some()
}

/// The program an agent launch here under `settings` needs besides the
/// agent's own: that of the host it runs in a session of.
pub(crate) fn launcher_program(settings: &Effective) -> Option<&'static str> {
    let terminal = Terminal {
        shows: on_terminal(),
        hosts: serving_hosts(),
        attaching: attaching_hosts(),
        ..Terminal::default()
    };
    launcher_program_for(settings, &terminal)
}

/// [`launcher_program`] for an agent launched from `terminal`, as the
/// process it runs reports it.
pub fn launcher_program_for(settings: &Effective, terminal: &Terminal) -> Option<&'static str> {
    let host = current_for(settings, &terminal.hosts, terminal.shows);
    let serves = terminal.hosts.contains(&host.host.name());
    host.session_hosts_where(serves)
        .find(|host| terminal.attaching.contains(&host.name()))
        .and_then(Host::launches_sessions)
        .map(Attaches::launcher_program)
}

/// The hosts whose new sessions this process's terminal can attach to.
pub fn attaching_hosts() -> Vec<HostName> {
    hosts()
        .filter(|host| host.attaches().is_some())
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

/// Forget every host's place this test process inherited from the terminal
/// that runs the tests, so code under test finds no place of the runner's,
/// whose host it would ask.
///
/// # Safety
///
/// No other thread reads or writes the environment meanwhile.
#[cfg(any(test, feature = "test-support"))]
pub unsafe fn forget_inherited_places() {
    for name in hosts()
        .filter_map(Host::places)
        .flat_map(|places| places.place_variables().iter().copied())
    {
        // SAFETY: the caller keeps other threads off the environment.
        unsafe { std::env::remove_var(name) };
    }
}

/// The host named `name`, where config enables it.
pub(crate) fn enabled_host(settings: &Effective, name: HostName) -> Option<&'static dyn Host> {
    Configured::all(settings)
        .find(|host| host.options.enabled && host.host.name() == name)
        .map(|host| host.host)
}

pub fn names_places(host: &dyn Host) -> bool {
    host.places().is_some_and(Places::names_places)
}

/// Where `place`, a place its host opened for `name`, runs and how to reach
/// it, as a background start reports it; `None` for a host without places.
pub fn background_place(place: &Origin, name: &str) -> Option<String> {
    named(place.host)
        .places()
        .map(|places| places.background_place(name))
}

/// The host named `name`, or the plain terminal, which keeps places no
/// host does.
pub fn named(name: HostName) -> &'static dyn Host {
    hosts().find(|host| host.name() == name).unwrap_or(&Plain)
}

#[cfg(test)]
mod tests;
