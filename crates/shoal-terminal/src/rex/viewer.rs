//! A terminal view of one block of Shoal's Rex server. It draws the block's screen, passes the
//! program's output through and types what the person types, so any terminal shows the agent
//! without a Rex app. Closing the view leaves the block, its program and other viewers running.
mod input;
mod output;
mod size;
mod terminal;

use std::{path::Path, time::Duration};

use anyhow::{Context as _, Result, bail};
use backon::{BackoffBuilder as _, ConstantBuilder};
use shoal_rex::{
    BlockId, BlockRef, ClientId,
    control::{
        Claim, ClientInfo, ClientKind, Control, Event, EventScope, Origin, SessionEvent,
        Subscription, Update, Updates,
    },
    data::{BlockStream, End, StreamEvent},
};
use tokio::{io::AsyncWriteExt as _, time::Instant};

use input::{Input, Typed};
use output::Output;
use size::{Sizing, Step};
use terminal::Screen;

/// How long an unfinished escape sequence waits for the rest before it counts as keys.
const ESCAPE_WAIT: Duration = Duration::from_millis(25);
/// Output that arrives this soon after the screen was read may already be on it.
const PAINT_GRACE: Duration = Duration::from_millis(20);
/// How long the screen waits for output to pause before it is read anyway.
const PAINT_SETTLE: Duration = Duration::from_millis(500);
const PAINT_ATTEMPTS: usize = 8;
/// How long a person's first keys wait for the program to redraw at the size their view gave
/// the block.
const REDRAW_WAIT: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// The person detached, or the terminal went away.
    Detached,
    Closed,
    /// A new server process took over, and the block may have ended with the previous one.
    ServerRestarted,
}

/// Shows the block `block` of the server at `socket` on `screen` until the person detaches or
/// the block closes. A block whose window moved to another session stays in view.
async fn view(socket: &Path, block: &BlockId, screen: Screen) -> Result<Ended> {
    let (control, mut updates) = connect(socket).await?;
    updates.next().await.context("Rex sent no snapshot")?;
    let block = located(&control, block)
        .await?
        .context("the Rex block is gone")?;
    let stream = BlockStream::open(&control, block.clone(), None).await?;
    let mut viewer = Viewer {
        control,
        updates,
        block,
        stream,
        screen,
        sizing: Sizing::Passive,
        input: Input::default(),
        held_until: None,
        output: Output::default(),
    };
    viewer.take_size_if_free().await?;
    let ended = viewer.run().await;
    viewer.leave().await;
    ended
}

async fn connect(socket: &Path) -> Result<(Control, Updates)> {
    let client = ClientInfo {
        kind: ClientKind::Cli,
        name: "shoal attach".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let subscription = Subscription {
        scope: EventScope::Session,
        sessions: Vec::new(),
        terminal_tickets: false,
    };
    Ok(Control::connect(socket, client, subscription).await?)
}

/// `block` in the session that holds it now.
async fn located(control: &Control, block: &BlockId) -> Result<Option<BlockRef>> {
    let session = control.session_of(block).await?;
    Ok(session.map(|session| BlockRef {
        session,
        block: block.clone(),
    }))
}

/// Rex closes a block in one session before its window opens in the next, so a moved block
/// takes a moment to be found again.
fn move_delays() -> ConstantBuilder {
    ConstantBuilder::new()
        .with_delay(Duration::from_millis(100))
        .with_max_times(10)
}

struct Viewer {
    control: Control,
    updates: Updates,
    block: BlockRef,
    stream: BlockStream,
    screen: Screen,
    sizing: Sizing,
    input: Input,
    /// When the bytes the input holds count as keys.
    held_until: Option<Instant>,
    output: Output,
}

async fn due(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

enum Wake {
    Stream(shoal_rex::Result<StreamEvent>),
    Control(Option<Update>),
    Read(Option<Vec<u8>>),
    Resized,
    Quiet,
}

impl Viewer {
    async fn run(&mut self) -> Result<Ended> {
        loop {
            let wake = tokio::select! {
                event = self.stream.next() => Wake::Stream(event),
                update = self.updates.next() => Wake::Control(update),
                read = self.screen.input.recv() => Wake::Read(read),
                Ok(()) = self.screen.size.changed() => Wake::Resized,
                () = due(self.held_until) => Wake::Quiet,
            };
            let ended = match wake {
                Wake::Stream(event) => self.streamed(event?).await?,
                Wake::Control(update) => {
                    self.followed(update.context("the Rex control connection closed")?)
                        .await?;
                    None
                }
                Wake::Read(None) => Some(Ended::Detached),
                Wake::Read(Some(bytes)) => {
                    let typed = self.sort(Some(&bytes));
                    self.typed(typed).await?
                }
                Wake::Resized => {
                    self.apply(self.sizing.resized()).await?;
                    None
                }
                Wake::Quiet => {
                    let typed = self.sort(None);
                    self.typed(typed).await?
                }
            };
            if let Some(ended) = ended {
                return Ok(ended);
            }
        }
    }

    /// Sorts `read`, or flushes what the input holds once no more of it came in time. The
    /// wait starts when the input begins to hold bytes, whatever else the view does meanwhile.
    fn sort(&mut self, read: Option<&[u8]>) -> Vec<Typed> {
        let mut typed = Vec::new();
        match read {
            Some(bytes) => self.input.feed(bytes, &mut typed),
            None => self.input.flush(&mut typed),
        }
        self.held_until = match self.input.holds() {
            true => Some(
                self.held_until
                    .unwrap_or_else(|| Instant::now() + ESCAPE_WAIT),
            ),
            false => None,
        };
        typed
    }

    async fn streamed(&mut self, event: StreamEvent) -> Result<Option<Ended>> {
        match event {
            StreamEvent::Output(bytes) => {
                self.show(&bytes).await?;
                Ok(None)
            }
            StreamEvent::Snapshot { .. } => self.paint().await,
            StreamEvent::Metadata(_) => Ok(None),
            StreamEvent::Ended(end) => self.ended(end).await,
        }
    }

    /// A stream that ended because the block's window moved continues in its new session.
    async fn ended(&mut self, end: End) -> Result<Option<Ended>> {
        match end {
            End::ServerRestarted => Ok(Some(Ended::ServerRestarted)),
            End::BlockClosed | End::Finished => {
                let mut delays = move_delays().build();
                loop {
                    if let Some(block) = located(&self.control, &self.block.block).await? {
                        self.reopen(block).await?;
                        return Ok(None);
                    }
                    let Some(delay) = delays.next() else {
                        return Ok(Some(Ended::Closed));
                    };
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    async fn reopen(&mut self, block: BlockRef) -> Result<()> {
        let stream = BlockStream::open(&self.control, block.clone(), None).await?;
        let previous = std::mem::replace(&mut self.stream, stream);
        previous.detach().await;
        self.block = block;
        self.refresh_owner().await
    }

    async fn followed(&mut self, update: Update) -> Result<()> {
        match update {
            Update::Closed(error) => Err(error.into()),
            Update::Snapshot(snapshot) if snapshot.origin != Origin::Connected => {
                self.refresh_owner().await
            }
            Update::Snapshot(_) => Ok(()),
            Update::Event { event, .. } => match event {
                Event::Session {
                    event: SessionEvent::BlockOwnerChanged { block, owner, .. },
                    ..
                } if block == self.block.block => {
                    let client = self.control.client();
                    let steps = self.sizing.owner_changed(owner.as_ref(), client.as_ref());
                    self.apply(steps).await
                }
                _ => Ok(()),
            },
        }
    }

    /// Takes the block's size when no other client holds it.
    async fn take_size_if_free(&mut self) -> Result<()> {
        let owner = self.owner().await?;
        let (sizing, steps) = Sizing::opened(owner.as_ref());
        self.sizing = sizing;
        self.apply(steps).await
    }

    /// Rex may have forgotten this client, which ends its ownership, or the block may have a
    /// new owner, so this viewer follows the size the block has now.
    async fn refresh_owner(&mut self) -> Result<()> {
        let owner = self.owner().await?;
        let client = self.control.client();
        let steps = self.sizing.owner_changed(owner.as_ref(), client.as_ref());
        self.apply(steps).await
    }

    async fn owner(&self) -> Result<Option<ClientId>> {
        Ok(self.control.terminal_size(&self.block).await?.owner)
    }

    async fn typed(&mut self, typed: Vec<Typed>) -> Result<Option<Ended>> {
        for piece in typed {
            match piece {
                Typed::Detach => return Ok(Some(Ended::Detached)),
                Typed::Keys(text) => {
                    if let Some(ended) = self.take_over_for_keys().await? {
                        return Ok(Some(ended));
                    }
                    self.send(&text).await?;
                }
                Typed::Reports(text) if self.sizing == Sizing::Active => self.send(&text).await?,
                Typed::Reports(_) => {}
            }
        }
        Ok(None)
    }

    /// Hands the block to this view before a person's keys reach its program. A program can
    /// drop a key it reads as the resize's SIGWINCH arrives, as nano does, so after a resize
    /// that changes the size the keys wait for the program's redraw.
    async fn take_over_for_keys(&mut self) -> Result<Option<Ended>> {
        let steps = self.sizing.typed();
        if !steps.contains(&Step::Resize) {
            return self.apply(steps).await.map(|()| None);
        }
        let before = self.control.terminal_size(&self.block).await;
        if let Some(ended) = self.show_arrived().await? {
            return Ok(Some(ended));
        }
        self.apply(steps).await?;
        let size = *self.screen.size.borrow();
        match before {
            Ok(before) if (before.columns, before.rows) == (size.columns, size.rows) => Ok(None),
            _ => self.redrawn().await,
        }
    }

    /// Shows the stream events that already arrived, so only output after a resize counts as
    /// the program's redraw. Events that arrive meanwhile wait, so a program that floods output
    /// cannot hold the keys.
    async fn show_arrived(&mut self) -> Result<Option<Ended>> {
        for _ in 0..self.stream.arrived() {
            // Painting a snapshot reads events too, so fewer may remain than were counted.
            let event = tokio::select! {
                biased;
                event = self.stream.next() => event?,
                () = std::future::ready(()) => return Ok(None),
            };
            if let Some(ended) = self.streamed(event).await? {
                return Ok(Some(ended));
            }
        }
        Ok(None)
    }

    /// Shows the stream until the program writes, or for at most [`REDRAW_WAIT`].
    async fn redrawn(&mut self) -> Result<Option<Ended>> {
        let deadline = Instant::now() + REDRAW_WAIT;
        loop {
            let event = tokio::select! {
                () = tokio::time::sleep_until(deadline) => return Ok(None),
                event = self.stream.next() => event?,
            };
            let output = matches!(event, StreamEvent::Output(_));
            if let Some(ended) = self.streamed(event).await? {
                return Ok(Some(ended));
            }
            if output {
                return Ok(None);
            }
        }
    }

    /// Types `text` once. Input that meets a reconnecting connection or a closing block is
    /// dropped rather than typed later.
    async fn send(&self, text: &str) -> Result<()> {
        passing(self.control.write(&self.block, text).await)
    }

    async fn apply(&self, steps: &[Step]) -> Result<()> {
        for step in steps {
            let done = match step {
                Step::Claim => (self.control)
                    .own_block(&self.block, Claim::Take)
                    .await
                    .map(drop),
                Step::Resize => {
                    let size = *self.screen.size.borrow();
                    (self.control)
                        .resize(&self.block, size.columns, size.rows)
                        .await
                }
            };
            passing(done)?;
        }
        Ok(())
    }

    async fn show(&mut self, bytes: &[u8]) -> Result<()> {
        let queries = self.output.scan(bytes);
        self.input.expect_position_reports(queries);
        self.write(bytes).await
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let output = &mut self.screen.output;
        output
            .write_all(bytes)
            .await
            .context("write to the terminal")?;
        output.flush().await.context("write to the terminal")
    }

    /// Draws the block's screen. Rex formats the screen apart from the stream, so the screen is
    /// read while no output arrives, and the output it already holds is dropped.
    async fn paint(&mut self) -> Result<Option<Ended>> {
        let mut attempt = 1;
        loop {
            if let Some(end) = self.settle().await? {
                return self.ended(end).await;
            }
            let request = self.control.screen(&self.block);
            let (screen, output) = match during_output(&mut self.stream, request).await? {
                Read::Ended(end) => return self.ended(end).await,
                Read::Screen { screen, output } => (screen, output),
            };
            if !output || attempt == PAINT_ATTEMPTS {
                let painted = self.output.repaint(&screen?);
                self.write(painted.as_bytes()).await?;
                return Ok(None);
            }
            attempt += 1;
        }
    }

    /// Waits up to [`PAINT_SETTLE`] for a pause in the output, dropping what arrives meanwhile.
    async fn settle(&mut self) -> Result<Option<End>> {
        let deadline = tokio::time::Instant::now() + PAINT_SETTLE;
        loop {
            let pause = tokio::time::sleep(PAINT_GRACE);
            let event = tokio::select! {
                () = pause => return Ok(None),
                () = tokio::time::sleep_until(deadline) => return Ok(None),
                event = self.stream.next() => event?,
            };
            if let StreamEvent::Ended(end) = event {
                return Ok(Some(end));
            }
        }
    }

    /// Returns the terminal to how the view found it and ends the stream.
    async fn leave(mut self) {
        let left = self.output.leave();
        let _ = self.write(left.as_bytes()).await;
        self.stream.detach().await;
    }
}

enum Read {
    Ended(End),
    Screen {
        screen: shoal_rex::Result<String>,
        /// Output arrived while Rex read the screen, which may or may not include it.
        output: bool,
    },
}

/// Runs `request` and reads the stream until [`PAINT_GRACE`] after it.
async fn during_output(
    stream: &mut BlockStream,
    request: impl Future<Output = shoal_rex::Result<String>>,
) -> Result<Read> {
    let mut output = false;
    let mut request = std::pin::pin!(request);
    let screen = loop {
        tokio::select! {
            screen = &mut request => break screen,
            event = stream.next() => match event? {
                StreamEvent::Ended(end) => return Ok(Read::Ended(end)),
                StreamEvent::Output(_) => output = true,
                StreamEvent::Snapshot { .. } | StreamEvent::Metadata(_) => {}
            },
        }
    };
    let mut grace = std::pin::pin!(tokio::time::sleep(PAINT_GRACE));
    loop {
        tokio::select! {
            () = &mut grace => return Ok(Read::Screen { screen, output }),
            event = stream.next() => match event? {
                StreamEvent::Ended(end) => return Ok(Read::Ended(end)),
                StreamEvent::Output(_) => output = true,
                StreamEvent::Snapshot { .. } | StreamEvent::Metadata(_) => {}
            },
        }
    }
}

/// Lets a view continue past a call that failed because the control connection is
/// reconnecting or the block is closing. The stream reports either.
fn passing(done: shoal_rex::Result<()>) -> Result<()> {
    match done {
        Err(error) if !(error.retryable() || error.is_missing_target()) => Err(error.into()),
        _ => Ok(()),
    }
}

/// Shows `block` of the server at `socket`, called `name`, on this process's terminal.
pub(super) async fn show_here(socket: &Path, block: &str, name: &str) -> Result<()> {
    let (terminal, screen) = terminal::Terminal::open()?;
    let ended = view(socket, &BlockId::new(block), screen).await;
    drop(terminal);
    match ended? {
        Ended::Detached | Ended::Closed => Ok(()),
        Ended::ServerRestarted => bail!(
            "Shoal's Rex server restarted, so {name} may have ended with it. Run shoal attach again to see whether it still runs"
        ),
    }
}

#[cfg(test)]
mod tests;
