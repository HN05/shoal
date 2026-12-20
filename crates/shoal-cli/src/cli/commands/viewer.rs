//! `shoal attach` and terminal `shoal demo open` on another joined machine. That
//! machine shows the session or demo on a terminal of its own, which
//! `shoal-client`'s follower follows across dropped links. This one shows it
//! in raw mode, sending every key and each new size, so the host's own detach
//! key detaches. It sends a pasted image as a file attached to the viewed
//! space. Ctrl-C stops it while the link is down, and after an update
//! the installed release takes it up.
use std::{
    ffi::OsString,
    io::Read as _,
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

use crate::{
    cli::{
        args::sessions::{View, ViewedAgain},
        context::Context,
    },
    client::following::{self, Again, Ended, Followed, Follower},
    env::Environment,
    installed,
    model::QueueEntry,
};

mod display;
mod pasting;
mod terminal;

use display::Shown;
use pasting::{Paster, Typing};
use terminal::RawTerminal;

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
        View::Conversation => Followed::Session {
            space,
            viewer: viewer(None, None),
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
    let paster = Paster::new(ctx, &followed);
    let mut typing = Typing::new(ctx, &paster);
    let Follower { mut events, input } =
        following::follow(&ctx.paths, followed, machine.to_owned(), again);
    loop {
        let frame = tokio::select! {
            event = events.recv() => match shown.show(event, &ctx.env)? {
                Some(ended) => return Ok(ended),
                None => continue,
            },
            typed = keys.recv() => match shown.typed(typed)? {
                ToSession::Keys(keys) => {
                    typing.typed(keys);
                    continue;
                }
                frame => frame,
            },
            frame = typing.next(), if typing.waits() => match frame {
                Some(frame) => frame,
                None => continue,
            },
            _ = resizes.recv() => match terminal_size() {
                Some(size) => ToSession::Resize(size),
                None => continue,
            },
        };
        // The follower outlives the attach only by its last event.
        let _ = input.send(frame);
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
    fn chosen(&self, place: Origin) {
        self.register(View::Session { place });
    }

    /// Follow the space to `machine`, where the attach has yet to choose
    /// a session, so it has no place to return to until it does.
    fn moved(&mut self, machine: &str) {
        machine.clone_into(&mut self.machine);
        installed::forget_resume();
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

#[cfg(test)]
mod tests;
