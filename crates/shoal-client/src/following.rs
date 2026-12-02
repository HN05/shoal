//! Following a terminal on another machine, a session's or a terminal
//! demo's, across dropped links: a task attaches, shows what it sends and
//! attaches again once the machine answers, until its caller stops it.
use std::time::Duration;

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    attaching::{ChosenSession, FromSession, Terminal, TerminalSize, ToSession, Viewer},
    space_names::SpaceSelector,
};
use tokio::sync::mpsc;

use crate::{
    attaching::{Keys, Screen},
    connection::{self, Daemon},
};

/// The first wait before attaching again after a dropped link, which
/// doubles up to [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How many events wait for the caller before the task stops reading the
/// screen.
const EVENTS: usize = 64;

/// What a follower shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// A session of a space, as an attach there chooses it.
    Session { space: SpaceId, viewer: Viewer },
    /// A space's terminal demo.
    Demo {
        space: SpaceId,
        name: String,
        terminal: Terminal,
    },
}

/// Which lost links the follower attaches again after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Only one that dropped once attached; a first attach that loses the
    /// link fails.
    OnceAttached,
    /// Any, the first attach's too, as for a view an earlier release left
    /// for an update.
    Always,
}

/// What the follower reports, in order.
#[derive(Debug)]
pub enum Event {
    /// The attach got through, the first time or again after a lost link.
    Attached,
    /// Bytes the terminal there wrote.
    Screen(Vec<u8>),
    /// The session the machine chose, whose place attaching again names.
    Chosen(ChosenSession),
    /// The link dropped. `running`, such as the session, keeps running
    /// there, and the follower attaches again after `wait`.
    Lost { running: String, wait: Duration },
    /// The attach ended there; the last event.
    Ended(Ended),
    /// The follower failed; the last event.
    Failed(anyhow::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// The attach's exit code.
    pub code: i32,
    /// Whether it left its session running.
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
    daemon: &(impl Daemon + Clone + Send + 'static),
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
        waits: Waits::default(),
    };
    tokio::spawn(following.run(events));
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
    /// `machine`, which it names: the session `chosen` there, else the start
    /// it follows. It neither wakes nor restores an agent a second time.
    fn again(&mut self, chosen: Option<&ChosenSession>, machine: &str) -> Result<String> {
        match self {
            Self::Session { viewer, .. } => {
                if let Some(session) = chosen {
                    viewer.again = Some(session.place.clone());
                    return Ok(session.name.clone());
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
}

/// Whether attaching failed because the link to the machine is down, which
/// the follower waits out.
fn lost(error: &anyhow::Error) -> bool {
    connection::machine_unreachable(error)
        || connection::is_unreachable(error)
        || connection::stream_closed(error)
}

/// The waits before attaching again: they double while attaching fails,
/// and start over once it gets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waits {
    next: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self { next: FIRST_WAIT }
    }
}

impl Waits {
    fn take(&mut self) -> Duration {
        let wait = self.next;
        self.next = (wait * 2).min(LONGEST_WAIT);
        wait
    }

    fn attached(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Default)]
struct Reported {
    /// The session it chose, once it says.
    chosen: Option<ChosenSession>,
    /// Whether it left that session running, once it says so.
    left_open: bool,
}

struct Following<D> {
    daemon: D,
    followed: Followed,
    machine: String,
    again: Again,
    input: Input,
    reported: Reported,
    waits: Waits,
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
                        .while_down(tokio::time::sleep(self.waits.take()))
                        .await;
                    continue;
                }
                Err(error) => return Err(error),
            };
            self.waits.attached();
            let _ = events.send(Event::Attached).await;
            if let Some(code) = self.show(screen, keys, events).await {
                let open = self.reported.left_open;
                return Ok(Ended { code, open });
            }
            let chosen = self.reported.chosen.as_ref();
            let running = self.followed.again(chosen, &self.machine)?;
            self.again = Again::Always;
            let wait = self.waits.take();
            let _ = events.send(Event::Lost { running, wait }).await;
            self.input.while_down(tokio::time::sleep(wait)).await;
        }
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
                reported.chosen = Some(session.clone());
                Event::Chosen(session)
            }
            Ok(Some(FromSession::Left(open))) => {
                reported.left_open = open;
                continue;
            }
            Ok(Some(FromSession::Exited(code))) => return Some(code),
            Ok(None) | Err(_) => return None,
        };
        let _ = events.send(event).await;
    }
}

/// The caller's keys and sizes, with the last size it sent.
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
            && keys.send(&ToSession::Resize(size)).await.is_err()
        {
            return;
        }
        while let Some(frame) = self.frames.recv().await {
            if let ToSession::Resize(size) = frame {
                self.size = Some(size);
            }
            if keys.send(&frame).await.is_err() {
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
