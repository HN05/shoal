//! The keys an asleep agent's place reads: its terminal without echo, line
//! editing or signal keys, so typing never garbles the status block and
//! Ctrl-C reaches the block as a key.
use std::{
    fs::File,
    io::{IsTerminal, Read},
};

use anyhow::{Context, Result};
use rustix::{
    fs::{Mode, OFlags},
    termios::{InputModes, LocalModes, OptionalActions, QueueSelector, SpecialCodeIndex, Termios},
};
use tokio::io::unix::AsyncFd;

/// A key that decides the wait.
#[derive(Debug, PartialEq, Eq)]
pub(in super::super) enum Key {
    /// Enter: wake the agent now.
    Wake,
    /// Ctrl-C, or Ctrl-\ as its quit signal did: stop waiting and leave the
    /// agent stopped.
    Stop,
}

/// The terminal on standard input, read in the key mode until dropped,
/// which restores its previous settings.
pub(super) struct Keys {
    terminal: AsyncFd<File>,
    previous: Termios,
}

impl Keys {
    /// Read the keys of the terminal on standard input. Only when the block
    /// shows on standard error and the wrapper holds the terminal in the
    /// foreground, as it does once its agent stopped; `None` otherwise.
    pub(super) fn open() -> Option<Self> {
        if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal() && foreground()) {
            return None;
        }
        match Self::read_terminal() {
            Ok(keys) => Some(keys),
            Err(error) => {
                eprintln!("shoal: cannot read keys from the terminal: {error:#}");
                None
            }
        }
    }

    fn read_terminal() -> Result<Self> {
        // A file of its own, so its non-blocking reads leave the agent's
        // standard input as it was.
        let name =
            rustix::termios::ttyname(std::io::stdin(), Vec::new()).context("name the terminal")?;
        let flags = OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(
            rustix::fs::open(name.as_c_str(), flags, Mode::empty()).context("open the terminal")?,
        );
        let previous = rustix::termios::tcgetattr(&file).context("read the terminal's settings")?;
        // SAFETY: the `File` it owns keeps its descriptor open, naming the
        // same terminal, until the `AsyncFd` drops it.
        let terminal = unsafe { AsyncFd::register(file) };
        let terminal = terminal
            .map_err(std::io::Error::from)
            .context("watch the terminal")?;
        apply(terminal.get_ref(), &key_mode(previous.clone()))?;
        discard_typed(terminal.get_ref());
        Ok(Self { terminal, previous })
    }

    /// The next key that decides the wait. A terminal that closed or
    /// failed decides nothing; its session's end stops the wrapper.
    pub(super) async fn next(&mut self) -> Key {
        let mut input = [0; 64];
        loop {
            let Ok(mut ready) = self.terminal.readable_mut().await else {
                return std::future::pending().await;
            };
            match ready.try_io(|terminal| terminal.get_mut().read(&mut input)) {
                Ok(Ok(0)) => return std::future::pending().await,
                Ok(Ok(read)) => {
                    if let Some(key) = key_in(&input[..read]) {
                        return key;
                    }
                }
                Ok(Err(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Ok(Err(_)) => return std::future::pending().await,
                Err(_would_block) => {}
            }
        }
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        let _ = apply(self.terminal.get_ref(), &self.previous);
    }
}

/// The first key in `input` that decides the wait; others, and the escape
/// sequences of keys such as arrows, decide nothing.
fn key_in(input: &[u8]) -> Option<Key> {
    input.iter().find_map(|byte| match byte {
        b'\r' | b'\n' => Some(Key::Wake),
        0x03 | 0x1c => Some(Key::Stop),
        _ => None,
    })
}

/// `settings` without echo, line editing, signal keys or flow control, so
/// each key reaches the wrapper as it is typed and shows nothing.
fn key_mode(mut settings: Termios) -> Termios {
    (settings.local_modes)
        .remove(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG | LocalModes::IEXTEN);
    settings.input_modes.remove(InputModes::IXON);
    settings.special_codes[SpecialCodeIndex::VMIN] = 1;
    settings.special_codes[SpecialCodeIndex::VTIME] = 0;
    settings
}

/// Whether this process's group is the foreground of the terminal on
/// standard input, which it reads without being stopped.
fn foreground() -> bool {
    rustix::termios::tcgetpgrp(std::io::stdin())
        .is_ok_and(|group| group == rustix::process::getpgrp())
}

/// Discard input not yet read, which was typed to the agent before it
/// stopped, so only keys pressed at the block count.
fn discard_typed(terminal: &File) {
    let _ = rustix::termios::tcflush(terminal, QueueSelector::IFlush);
}

fn apply(terminal: &File, settings: &Termios) -> Result<()> {
    // TCSANOW neither drains output nor discards input.
    rustix::termios::tcsetattr(terminal, OptionalActions::Now, settings)
        .context("set the terminal's settings")
}

#[cfg(test)]
mod tests;
