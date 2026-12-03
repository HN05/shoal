//! `shoal attach` and terminal `shoal demo` on another joined machine. That
//! machine shows the session or demo on a terminal of its own, which
//! `shoal-client`'s follower follows across dropped links. This one shows it
//! in raw mode, sending every key and each new size, so the host's own detach
//! key detaches. Ctrl-C stops it while the link is down, and after an update
//! the installed release takes it up.
use std::{
    ffi::OsString,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    attaching::{Terminal, TerminalSize, ToSession, Viewer, ViewerApp},
    sessions::Origin,
};
use tokio::{
    signal::unix::{Signal, SignalKind, signal},
    sync::mpsc,
};

use shoal_core::execution::INPUT_MODES_RESET;

use crate::{
    cli::{
        args::sessions::{View, ViewedAgain},
        context::Context,
    },
    client::following::{self, Again, Ended, Event, Followed, Follower},
    env::Environment,
    installed,
    model::QueueEntry,
};

const CTRL_C: u8 = 0x03;

pub(in crate::cli::commands) async fn session(
    env: &Environment,
    space: SpaceId,
    session: Option<String>,
) -> Followed {
    let viewer = Viewer {
        session,
        again: None,
        started: None,
        terminal: this_terminal(env).await,
    };
    Followed::Session { space, viewer }
}

/// The session of the agent the start of `entry`, in the space `space`,
/// starts, once it runs there.
pub(in crate::cli::commands) async fn started(
    env: &Environment,
    space: SpaceId,
    entry: QueueEntry,
) -> Followed {
    let viewer = Viewer {
        session: None,
        again: None,
        started: Some(Box::new(entry)),
        terminal: this_terminal(env).await,
    };
    Followed::Session { space, viewer }
}

pub(in crate::cli::commands) async fn demo(
    env: &Environment,
    space: SpaceId,
    name: String,
) -> Followed {
    let terminal = this_terminal(env).await;
    Followed::Demo {
        space,
        name,
        terminal,
    }
}

/// What an earlier release viewed before an update.
pub(in crate::cli::commands) async fn resumed(
    env: &Environment,
    space: SpaceId,
    view: View,
) -> Followed {
    let terminal = this_terminal(env).await;
    let viewer = |again, started| Viewer {
        session: None,
        again,
        started,
        terminal: terminal.clone(),
    };
    match view {
        View::Session { place } => Followed::Session {
            space,
            viewer: viewer(Some(place), None),
        },
        View::Started { entry } => Followed::Session {
            space,
            viewer: viewer(None, Some(entry)),
        },
        View::Demo { name } => Followed::Demo {
            space,
            name,
            terminal,
        },
    }
}

/// What the installed release views again after an update: the place
/// of the session it returns to, else the start it follows. An attach
/// that has yet to choose a session has none.
fn resume_point(followed: &Followed) -> Option<View> {
    match followed {
        Followed::Session { viewer, .. } => match (&viewer.again, &viewer.started) {
            (Some(place), _) => Some(View::Session {
                place: place.clone(),
            }),
            (None, Some(entry)) => Some(View::Started {
                entry: entry.clone(),
            }),
            (None, None) => None,
        },
        Followed::Demo { name, .. } => Some(View::Demo { name: name.clone() }),
    }
}

/// A signal that ends this process, such as SIGTERM, ends the attach, leaving
/// the terminal as it found it.
pub(in crate::cli::commands) async fn view(
    ctx: &Context,
    followed: Followed,
    machine: &str,
) -> Result<Ended> {
    view_from(ctx, followed, machine, Again::OnceAttached).await
}

/// [`view`] of what an earlier release viewed before an update, which
/// attaches again once the machine answers.
pub(in crate::cli::commands) async fn view_again(
    ctx: &Context,
    followed: Followed,
    machine: &str,
) -> Result<Ended> {
    view_from(ctx, followed, machine, Again::Always).await
}

async fn view_from(
    ctx: &Context,
    followed: Followed,
    machine: &str,
    again: Again,
) -> Result<Ended> {
    let mut ended = Termination::watch()?;
    let mut raw = RawTerminal::enter()?;
    let attached = tokio::select! {
        attached = keep_attached(ctx, followed, machine, again) => attached?,
        signal = ended.signalled() => bail!("stopped by {signal}"),
    };
    raw.left_by_its_client();
    Ok(attached)
}

/// A daemon of another protocol fails it, so that the installed release
/// takes the view up once the terminal is restored.
async fn keep_attached(
    ctx: &Context,
    followed: Followed,
    machine: &str,
    again: Again,
) -> Result<Ended> {
    let mut keys = typed_keys();
    let mut resizes = signal(SignalKind::window_change()).context("watch the terminal's size")?;
    let mut shown = Shown::new(&ctx.paths.state, &followed, machine);
    let Follower { mut events, input } =
        following::follow(&ctx.paths, followed, machine.to_owned(), again);
    loop {
        let frame = tokio::select! {
            event = events.recv() => match shown.show(event)? {
                Some(ended) => return Ok(ended),
                None => continue,
            },
            typed = keys.recv() => shown.typed(typed)?,
            _ = resizes.recv() => match terminal_size() {
                Some(size) => ToSession::Resize(size),
                None => continue,
            },
        };
        // The follower outlives the attach only by its last event.
        let _ = input.send(frame);
    }
}

/// What this terminal shows of the follower, and where the installed
/// release takes the view up.
struct Shown<'a> {
    machine: &'a str,
    link: Link,
    resume: Resume,
}

/// Whether the follower is attached, which makes Ctrl-C a key it sends on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Attaching,
    Attached,
    Down,
}

impl<'a> Shown<'a> {
    fn new(state: &Path, followed: &Followed, machine: &'a str) -> Self {
        let resume = Resume {
            state: state.to_owned(),
            space: followed.space().clone(),
            machine: machine.to_owned(),
        };
        if let Some(view) = resume_point(followed) {
            resume.register(view);
        }
        Self {
            machine,
            link: Link::Attaching,
            resume,
        }
    }

    /// The attach's end once `event` ends it.
    fn show(&mut self, event: Option<Event>) -> Result<Option<Ended>> {
        let Some(event) = event else {
            bail!("stopped following machine {}", self.machine);
        };
        match event {
            Event::Attached => self.link = Link::Attached,
            Event::Screen(bytes) => show_bytes(&bytes)?,
            Event::Chosen(session) => self.resume.chosen(session.place),
            Event::Lost { running, .. } => {
                self.link = Link::Down;
                lost_notice(self.machine, &running);
            }
            Event::Ended(ended) => return Ok(Some(ended)),
            Event::Failed(error) => return Err(error),
        }
        Ok(None)
    }

    /// The terminal is raw, so Ctrl-C is a key, which stops attaching while
    /// the follower is not attached.
    fn typed(&self, typed: Option<Vec<u8>>) -> Result<ToSession> {
        let Some(typed) = typed else {
            bail!("the terminal's input ended");
        };
        let machine = self.machine;
        match self.link {
            Link::Attaching if typed.contains(&CTRL_C) => {
                bail!("stopped attaching to machine {machine}")
            }
            Link::Down if typed.contains(&CTRL_C) => {
                bail!("stopped attaching again to machine {machine}")
            }
            _ => Ok(ToSession::Keys(typed)),
        }
    }
}

/// Where the installed release takes the view up after an update, once it
/// has a session or start to return to.
struct Resume {
    state: PathBuf,
    space: SpaceId,
    machine: String,
}

impl Resume {
    /// Returning to the session the machine chose, at `place`.
    fn chosen(&self, place: Origin) {
        self.register(View::Session { place });
    }

    fn register(&self, view: View) {
        let again = ViewedAgain {
            space: self.space.clone(),
            machine: self.machine.clone(),
            view,
        };
        let state = self.state.clone();
        installed::resume_with(move || resume_arguments(&state, &again));
    }
}

/// The signals that would end this process while its terminal is raw,
/// caught so that it restores the terminal first. In raw mode Ctrl-C is a
/// key the attach sends on; these come from elsewhere.
struct Termination(Vec<(&'static str, Signal)>);

impl Termination {
    fn watch() -> Result<Self> {
        let kinds = [
            ("SIGTERM", SignalKind::terminate()),
            ("SIGHUP", SignalKind::hangup()),
            ("SIGINT", SignalKind::interrupt()),
        ];
        let watched = kinds
            .into_iter()
            .map(|(name, kind)| Ok((name, signal(kind)?)));
        Ok(Self(
            watched
                .collect::<std::io::Result<_>>()
                .context("watch for signals")?,
        ))
    }

    async fn signalled(&mut self) -> &'static str {
        let arrivals = self.0.iter_mut().map(|(name, signal)| {
            Box::pin(async move {
                signal.recv().await;
                *name
            })
        });
        futures_util::future::select_all(arrivals).await.0
    }
}

/// The keys typed on this terminal, as it sends them. A thread reads them,
/// since a blocking read would hold the runtime open after the attach.
fn typed_keys() -> mpsc::UnboundedReceiver<Vec<u8>> {
    let (sender, receiver) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = [0; 4096];
        while let Ok(read @ 1..) = stdin.read(&mut buffer) {
            if sender.send(buffer[..read].to_vec()).is_err() {
                return;
            }
        }
    });
    receiver
}

/// `shoal attach` of `again`, in the state directory `state`.
fn resume_arguments(state: &Path, again: &ViewedAgain) -> Vec<OsString> {
    let again = serde_json::to_string(again).expect("a view serializes");
    let state = state.as_os_str().to_owned();
    [
        "--state-dir".into(),
        state,
        "attach".into(),
        "--resume".into(),
        again.into(),
    ]
    .into()
}

/// The host's client there can no longer switch off the input modes it turned
/// on here, such as mouse tracking, so this terminal does.
fn lost_notice(machine: &str, running: &str) {
    show_bytes(
        format!(
            "{INPUT_MODES_RESET}\r\nshoal: lost the connection to machine {machine}; {running} keeps running there. Reconnecting, Ctrl-C to stop\r\n"
        )
        .as_bytes(),
    )
    .ok();
}

fn show_bytes(bytes: &[u8]) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(bytes)?;
    Ok(stdout.flush()?)
}

/// This terminal, as the process that inherited `env` sees it.
async fn this_terminal(env: &Environment) -> Terminal {
    Terminal {
        size: terminal_size(),
        term: env.var("TERM").map(str::to_owned),
        apps: viewer_apps(env).await,
    }
}

fn terminal_size() -> Option<TerminalSize> {
    let (rows, columns) = shoal_core::execution::terminal_size(std::io::stdout())?;
    Some(TerminalSize { rows, columns })
}

async fn viewer_apps(env: &Environment) -> Vec<ViewerApp> {
    let mut apps = Vec::new();
    for host in crate::terminal::hosts() {
        if let Some(label) = host.viewer_app(env).await {
            apps.push(ViewerApp {
                host: host.name(),
                label,
            });
        }
    }
    apps
}

/// This terminal in raw mode, which it leaves however the attach ends,
/// switching off the emulator's input modes too unless the host's client
/// that turned them on left it.
struct RawTerminal {
    previous: libc::termios,
    left_by_client: bool,
}

impl RawTerminal {
    fn enter() -> Result<Self> {
        let mut settings = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes settings on success.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, settings.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error()).context("read the terminal's settings");
        }
        // SAFETY: tcgetattr succeeded.
        let previous = unsafe { settings.assume_init() };
        let mut raw = previous;
        // SAFETY: cfmakeraw and tcsetattr change only the settings given
        // and this terminal's.
        let entered = unsafe {
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw)
        };
        if entered != 0 {
            return Err(std::io::Error::last_os_error()).context("enter raw mode");
        }
        Ok(Self {
            previous,
            left_by_client: false,
        })
    }

    /// The host's client left the terminal as it found it, as when the
    /// attach there ended.
    fn left_by_its_client(&mut self) {
        self.left_by_client = true;
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        if !self.left_by_client {
            let _ = show_bytes(INPUT_MODES_RESET.as_bytes());
        }
        // SAFETY: restores the settings read from this terminal.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.previous) };
    }
}

#[cfg(test)]
mod tests;
