use std::{fs::File, io::Read as _, pin::Pin};

use anyhow::{Context as _, Result};
use rustix::{
    fs::{Mode, OFlags},
    termios::{OptionalActions, Termios, tcgetattr, tcsetattr},
};
use tokio::{
    io::{AsyncWrite, unix::AsyncFd},
    signal::unix::{SignalKind, signal},
    sync::{mpsc, watch},
    task::JoinHandle,
};

/// Without a size from the terminal, the size a new terminal usually has.
const FALLBACK_SIZE: Size = Size {
    columns: 80,
    rows: 24,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub(super) columns: u16,
    pub(super) rows: u16,
}

/// The terminal a view draws on.
pub(super) struct Screen {
    /// What the terminal sends, in reads. The view ends when it closes.
    pub(super) input: mpsc::Receiver<Vec<u8>>,
    pub(super) size: watch::Receiver<Size>,
    pub(super) output: Pin<Box<dyn AsyncWrite + Send + Sync>>,
}

/// This process's terminal in raw mode until dropped, which restores its settings.
pub(super) struct Terminal {
    previous: Termios,
    tasks: Vec<JoinHandle<()>>,
}

impl Terminal {
    pub(super) fn open() -> Result<(Self, Screen)> {
        let reader = TerminalReader::open()?;
        let mut ended = signal(SignalKind::terminate()).context("watch for signals")?;
        let mut hung_up = signal(SignalKind::hangup()).context("watch for signals")?;
        let mut resized = signal(SignalKind::window_change()).context("watch the size")?;
        let previous = tcgetattr(std::io::stdin()).context("read the terminal's settings")?;
        let mut raw = previous.clone();
        raw.make_raw();
        tcsetattr(std::io::stdin(), OptionalActions::Now, &raw).context("enter raw mode")?;
        let (sender, input) = mpsc::channel(64);
        let (sizes, size) = watch::channel(current_size());
        let reading = tokio::spawn(async move {
            tokio::select! {
                () = reader.forward(sender) => {}
                _ = ended.recv() => {}
                _ = hung_up.recv() => {}
            }
        });
        let sizing = tokio::spawn(async move {
            while resized.recv().await.is_some() {
                sizes.send_replace(current_size());
            }
        });
        let terminal = Self {
            previous,
            tasks: vec![reading, sizing],
        };
        let screen = Screen {
            input,
            size,
            output: Box::pin(tokio::io::stdout()),
        };
        Ok((terminal, screen))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        let _ = tcsetattr(std::io::stdin(), OptionalActions::Now, &self.previous);
    }
}

fn current_size() -> Size {
    match shoal_core::execution::terminal_size(std::io::stdout()) {
        Some((rows, columns)) => Size { columns, rows },
        None => FALLBACK_SIZE,
    }
}

struct TerminalReader(AsyncFd<File>);

impl TerminalReader {
    /// A file of its own, so its non-blocking reads leave standard input as it was, and no read
    /// outlives the view to take a key the shell should get.
    fn open() -> Result<Self> {
        let name =
            rustix::termios::ttyname(std::io::stdin(), Vec::new()).context("name the terminal")?;
        let flags = OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(
            rustix::fs::open(name.as_c_str(), flags, Mode::empty()).context("open the terminal")?,
        );
        // SAFETY: the `File` it owns keeps its descriptor open, naming the same terminal, until
        // the `AsyncFd` drops it.
        let terminal = unsafe { AsyncFd::register(file) };
        Ok(Self(
            terminal
                .map_err(std::io::Error::from)
                .context("watch the terminal")?,
        ))
    }

    /// Sends each read until the terminal closes or the view stops listening.
    async fn forward(mut self, sender: mpsc::Sender<Vec<u8>>) {
        let mut buffer = [0; 4096];
        loop {
            let Ok(mut ready) = self.0.readable_mut().await else {
                return;
            };
            match ready.try_io(|terminal| terminal.get_mut().read(&mut buffer)) {
                Ok(Ok(0)) => return,
                Ok(Ok(read)) => {
                    if sender.send(buffer[..read].to_vec()).await.is_err() {
                        return;
                    }
                }
                Ok(Err(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Ok(Err(_)) => return,
                Err(_would_block) => {}
            }
        }
    }
}
