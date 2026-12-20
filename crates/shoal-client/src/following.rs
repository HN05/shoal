use std::time::Duration;

use anyhow::{Result, bail};
use backon::ExponentialBuilder;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    attaching::{ChosenSession, FromSession, Terminal, TerminalSize, ToSession, Viewer},
    space_names::SpaceSelector,
};
use shoal_retry::Delays;
use tokio::sync::mpsc;

use crate::{
    attaching::{Keys, Screen},
    connection::{self, Daemon},
};

/// The first wait before attaching again after a dropped link.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The waits before attaching again while attaching fails. They start over
/// once it gets through.
fn reattaches() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(FIRST_WAIT)
        .with_max_delay(Duration::from_secs(30))
}

/// How many events wait for the caller before the task stops reading the
/// screen.
const EVENTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    Session {
        space: SpaceId,
        viewer: Viewer,
    },
    Demo {
        space: SpaceId,
        name: String,
        terminal: Terminal,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Only one that dropped once attached; a first attach that loses the
    /// link fails.
    OnceAttached,
    /// Any, the first attach's too, as for a view an earlier release left
    /// for an update.
    Always,
}

#[derive(Debug)]
pub enum Event {
    Attached,
    Screen(Vec<u8>),
    /// The session the machine chose, whose place attaching again names.
    Chosen(ChosenSession),
    /// The machine shows the conversation of an agent served over ACP,
    /// which attaching anew shows again.
    Conversation,
    /// A move took the space to the joined machine `machine`, where the
    /// follower attaches anew.
    Moved {
        machine: String,
    },
    /// The link dropped. `running`, such as the session, keeps running
    /// there, and the follower attaches again after `wait`.
    Lost {
        running: String,
        wait: Duration,
    },
    /// The attach ended there; the last event.
    Ended(Ended),
    /// The follower failed; the last event.
    Failed(anyhow::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub code: i32,
    pub open: bool,
}

/// A running follower. Dropping `events` stops it.
pub struct Follower {
    pub events: mpsc::Receiver<Event>,
    /// Keys and sizes for the terminal there. Keys sent while the link is
    /// down go nowhere; the last size goes there after each attach.
    pub input: mpsc::UnboundedSender<ToSession>,
}

/// Follow `followed`, on the machine `machine` names, in a task of its own.
/// The task reads the screen, which is not cancel-safe, so the caller
/// selects on the events freely.
pub fn follow(
    daemon: &(impl Daemon + Clone + crate::platform::MaybeSend + 'static),
    followed: Followed,
    machine: String,
    again: Again,
) -> Follower {
    let (events, received) = mpsc::channel(EVENTS);
    let (input, frames) = mpsc::unbounded_channel();
    let size = followed.terminal().size;
    let following = Following {
        daemon: daemon.clone(),
        followed,
        machine,
        again,
        input: Input { frames, size },
        reported: Reported::default(),
        waits: Delays::new(reattaches()),
    };
    crate::platform::spawn(following.run(events));
    Follower {
        events: received,
        input,
    }
}

impl Followed {
    pub fn space(&self) -> &SpaceId {
        match self {
            Self::Session { space, .. } | Self::Demo { space, .. } => space,
        }
    }

    fn terminal(&self) -> &Terminal {
        match self {
            Self::Session { viewer, .. } => &viewer.terminal,
            Self::Demo { terminal, .. } => terminal,
        }
    }

    async fn open(&self, daemon: &impl Daemon) -> Result<(Screen, Keys)> {
        match self {
            Self::Session { space, viewer } => {
                let space = SpaceSelector::id(space);
                crate::attaching::attach(daemon, space, viewer.clone()).await
            }
            Self::Demo {
                space,
                name,
                terminal,
            } => {
                let space = SpaceSelector::id(space);
                let (name, terminal) = (name.clone(), terminal.clone());
                let stream = crate::demos::open_terminal(daemon, space, name, terminal).await?;
                Ok((stream.screen, stream.keys))
            }
        }
    }

    /// Aim the next attach after a lost link at what keeps running on
    /// `machine`, which it names: the session the attach `shown` there chose,
    /// or the conversation it showed, else the start it follows. It neither
    /// wakes nor restores an agent a second time.
    fn again(&mut self, shown: Option<&Shown>, machine: &str) -> Result<String> {
        match self {
            Self::Session { viewer, .. } => {
                match shown {
                    Some(Shown::Session(session)) => {
                        viewer.again = Some(session.place.clone());
                        return Ok(session.name.clone());
                    }
                    // Showing it again follows the same session.
                    Some(Shown::Conversation) => return Ok("the conversation".to_owned()),
                    None => {}
                }
                // Following the start again finds the same agent.
                if let Some(entry) = &viewer.started {
                    return Ok(entry.name.to_string());
                }
                // An earlier release chose the session at this place.
                if viewer.again.is_some() {
                    return Ok("the session".to_owned());
                }
                bail!("lost the connection to machine {machine} before it chose a session");
            }
            Self::Demo { name, .. } => Ok(format!("demo {name}")),
        }
    }

    /// Aim the next attach at the space's agent anew, as a move took the
    /// space to another machine, where no session or start of this one is.
    fn moved(&mut self) {
        if let Self::Session { viewer, .. } = self {
            viewer.session = None;
            viewer.again = None;
            viewer.started = None;
        }
    }
}

/// Whether attaching failed because the link to the machine is down, which
/// the follower waits out.
fn lost(error: &anyhow::Error) -> bool {
    connection::machine_unreachable(error)
        || connection::is_unreachable(error)
        || connection::stream_closed(error)
}

#[derive(Debug, Default)]
struct Reported {
    shown: Option<Shown>,
    left_open: bool,
    /// The machine a move took the space to.
    moved: Option<String>,
}

/// What the attach on the other machine shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shown {
    Session(ChosenSession),
    /// The conversation of an agent served over ACP.
    Conversation,
}

struct Following<D> {
    daemon: D,
    followed: Followed,
    machine: String,
    again: Again,
    input: Input,
    reported: Reported,
    waits: Delays,
}

impl<D: Daemon> Following<D> {
    async fn run(mut self, events: mpsc::Sender<Event>) {
        let last = tokio::select! {
            () = events.closed() => return,
            followed = self.follow(&events) => match followed {
                Ok(ended) => Event::Ended(ended),
                Err(error) => Event::Failed(error),
            },
        };
        let _ = events.send(last).await;
    }

    async fn follow(&mut self, events: &mpsc::Sender<Event>) -> Result<Ended> {
        loop {
            let opening = self.followed.open(&self.daemon);
            let (screen, keys) = match self.input.while_down(opening).await {
                Ok(attached) => attached,
                Err(error) if self.again == Again::Always && lost(&error) => {
                    self.input
                        .while_down(crate::clock::sleep(self.waits.take()))
                        .await;
                    continue;
                }
                Err(error) => return Err(error),
            };
            self.waits.reset();
            let _ = events.send(Event::Attached).await;
            if let Some(code) = self.show(screen, keys, events).await {
                let Some(machine) = self.reported.moved.take() else {
                    let open = self.reported.left_open;
                    return Ok(Ended { code, open });
                };
                self.follow_move(machine, events).await;
                continue;
            }
            let shown = self.reported.shown.as_ref();
            let running = self.followed.again(shown, &self.machine)?;
            self.again = Again::Always;
            let wait = self.waits.take();
            let _ = events.send(Event::Lost { running, wait }).await;
            self.input.while_down(crate::clock::sleep(wait)).await;
        }
    }

    /// Attach anew on `machine`, which a move took the space to. The
    /// hub routes the attach there by the space's ID.
    async fn follow_move(&mut self, machine: String, events: &mpsc::Sender<Event>) {
        self.followed.moved();
        self.reported = Reported::default();
        self.machine.clone_from(&machine);
        self.again = Again::Always;
        let _ = events.send(Event::Moved { machine }).await;
    }

    /// The attach's exit code, or none once the link dropped. Keys go on
    /// apart from the screen, so a paste the other machine takes slowly
    /// never stops what the caller shows.
    async fn show(
        &mut self,
        screen: Screen,
        mut keys: Keys,
        events: &mpsc::Sender<Event>,
    ) -> Option<i32> {
        tokio::select! {
            shown = show_screen(screen, &mut self.reported, events) => shown,
            () = self.input.send_to(&mut keys) => None,
        }
    }
}

async fn show_screen(
    mut screen: Screen,
    reported: &mut Reported,
    events: &mpsc::Sender<Event>,
) -> Option<i32> {
    loop {
        let event = match screen.next().await {
            Ok(Some(FromSession::Screen(bytes))) => Event::Screen(bytes),
            Ok(Some(FromSession::Session(session))) => {
                reported.shown = Some(Shown::Session(session.clone()));
                Event::Chosen(session)
            }
            Ok(Some(FromSession::Conversation)) => {
                reported.shown = Some(Shown::Conversation);
                Event::Conversation
            }
            Ok(Some(FromSession::Left(open))) => {
                reported.left_open = open;
                continue;
            }
            Ok(Some(FromSession::Moved(machine))) => {
                reported.moved = Some(machine);
                continue;
            }
            Ok(Some(FromSession::Exited(code))) => return Some(code),
            Ok(None) | Err(_) => return None,
        };
        let _ = events.send(event).await;
    }
}

struct Input {
    frames: mpsc::UnboundedReceiver<ToSession>,
    size: Option<TerminalSize>,
}

impl Input {
    /// Send the last size, then each frame, to `keys` until the link drops.
    /// Once the caller drops its sender, the screen goes on alone.
    async fn send_to(&mut self, keys: &mut Keys) {
        // The size may have changed while the attach was asked for.
        if let Some(size) = self.size
            && keys.send(ToSession::Resize(size)).await.is_err()
        {
            return;
        }
        while let Some(frame) = self.frames.recv().await {
            if let ToSession::Resize(size) = frame {
                self.size = Some(size);
            }
            if keys.send(frame).await.is_err() {
                return;
            }
        }
        std::future::pending().await
    }

    /// Run `step` while the link is down, dropping the keys sent meanwhile
    /// and keeping the last size.
    async fn while_down<T>(&mut self, step: impl Future<Output = T>) -> T {
        tokio::pin!(step);
        loop {
            tokio::select! {
                // Drain what was sent before `step` is done, or keys typed
                // while the link was down reach the next attach.
                biased;
                Some(frame) = self.frames.recv() => {
                    if let ToSession::Resize(size) = frame {
                        self.size = Some(size);
                    }
                }
                done = &mut step => return done,
            }
        }
    }
}

#[cfg(test)]
mod tests;
