//! Asking a terminal whether it reads the Program Status Protocol. Every
//! terminal answers the device attributes request that follows the query,
//! so that reply without a protocol reply before it means the terminal
//! does not.
use std::{
    fs::File,
    io::{Read as _, Write as _},
    time::{Duration, Instant},
};

use rustix::termios::{LocalModes, OptionalActions, SpecialCodeIndex, Termios};

const QUERY: &[u8] = b"\x1b]7501;?\x1b\\\x1b[c";
/// How a terminal's reply to the protocol's query starts.
const PROTOCOL_REPLY: &[u8] = b"\x1b]7501;?";
/// How a primary device attributes reply starts, before its parameters and
/// final `c`.
const ATTRIBUTES_REPLY: &[u8] = b"\x1b[?";
/// The longest a terminal's read timer waits: 255 tenths of a second.
pub(super) const LONGEST_LIMIT: Duration = Duration::from_millis(25_500);

/// Whether `terminal` reads the protocol, by its replies within `limit`.
/// `limit`, at most [`LONGEST_LIMIT`], guards only against a terminal that
/// answers neither request. Input typed meanwhile is read with the replies
/// and lost.
pub(super) fn reads_protocol(terminal: &File, limit: Duration) -> bool {
    debug_assert!(
        limit <= LONGEST_LIMIT,
        "{limit:?} exceeds a terminal's read timer"
    );
    let Some(quiet) = Quiet::enter(terminal) else {
        return false;
    };
    if (&*terminal).write_all(QUERY).is_err() {
        return false;
    }
    let deadline = Instant::now() + limit;
    let mut replies = Vec::new();
    loop {
        if let Some(reads) = answer(&replies) {
            return reads;
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let mut read = [0; 256];
        match quiet.read_within(&mut read, left) {
            Ok(0) => break,
            Ok(count) => replies.extend_from_slice(&read[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    contains(&replies, PROTOCOL_REPLY)
}

/// What `replies` say once the device attributes reply ends: whether the
/// protocol's reply came before it.
fn answer(replies: &[u8]) -> Option<bool> {
    attributes_end(replies).map(|end| contains(&replies[..end], PROTOCOL_REPLY))
}

/// Where the first complete device attributes reply in `replies` ends.
fn attributes_end(replies: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(start) = find(&replies[from..], ATTRIBUTES_REPLY) {
        let parameters = from + start + ATTRIBUTES_REPLY.len();
        let rest = &replies[parameters..];
        let length = (rest.iter())
            .position(|byte| !byte.is_ascii_digit() && *byte != b';')
            .unwrap_or(rest.len());
        match rest.get(length) {
            Some(b'c') => return Some(parameters + length + 1),
            None => return None,
            Some(_) => from = parameters,
        }
    }
    None
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes
        .windows(wanted.len())
        .position(|window| window == wanted)
}

fn contains(bytes: &[u8], wanted: &[u8]) -> bool {
    find(bytes, wanted).is_some()
}

/// The terminal with echo and line editing off, so its replies are read as
/// they arrive and never shown; restored when dropped.
struct Quiet<'a> {
    terminal: &'a File,
    settings: Termios,
    previous: Termios,
}

impl<'a> Quiet<'a> {
    fn enter(terminal: &'a File) -> Option<Self> {
        let previous = rustix::termios::tcgetattr(terminal).ok()?;
        let mut quiet = previous.clone();
        quiet
            .local_modes
            .remove(LocalModes::ICANON | LocalModes::ECHO);
        quiet.special_codes[SpecialCodeIndex::VMIN] = 0;
        quiet.special_codes[SpecialCodeIndex::VTIME] = 0;
        rustix::termios::tcsetattr(terminal, OptionalActions::Now, &quiet).ok()?;
        Some(Self {
            terminal,
            settings: quiet,
            previous,
        })
    }

    /// Read what the terminal has, waiting up to `wait` for its first byte;
    /// nothing read means the wait passed or the terminal closed.
    ///
    /// The terminal's own read timer waits, not `poll`: macOS's `poll`
    /// does not support devices, so `/dev/tty` looks readable before the
    /// replies arrive.
    fn read_within(&self, read: &mut [u8], wait: Duration) -> std::io::Result<usize> {
        let mut timed = self.settings.clone();
        timed.special_codes[SpecialCodeIndex::VTIME] = tenths_of_a_second(wait);
        rustix::termios::tcsetattr(self.terminal, OptionalActions::Now, &timed)?;
        (&*self.terminal).read(read)
    }
}

/// `wait` rounded up to the tenths of a second a terminal's read timer
/// counts, at most [`LONGEST_LIMIT`].
fn tenths_of_a_second(wait: Duration) -> u8 {
    u8::try_from(wait.as_millis().div_ceil(100)).unwrap_or(u8::MAX)
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        let _ = rustix::termios::tcsetattr(self.terminal, OptionalActions::Now, &self.previous);
    }
}
