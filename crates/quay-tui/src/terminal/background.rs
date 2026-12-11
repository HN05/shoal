//! Asking the terminal for its background colour, which the client shades
//! its bands from.
use std::{
    io::{self, Write as _},
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// A colour as its red, green and blue.
pub type Rgb = (u8, u8, u8);

/// The background query, then a query every terminal answers, so that a
/// terminal that does not know the first still ends the wait.
const QUERY: &[u8] = b"\x1b]11;?\x1b\\\x1b[c";
/// How long a terminal gets to answer. One that answers does so at once.
const WAIT: Duration = Duration::from_millis(300);

/// The terminal's background colour, when it tells it. Call it in raw
/// mode, before anything else reads the terminal's input.
pub fn query() -> Option<Rgb> {
    let mut stdout = io::stdout();
    stdout.write_all(QUERY).ok()?;
    stdout.flush().ok()?;
    parse(&answer())
}

/// What the terminal sends until it has answered the last query, or until
/// it ran out of time.
fn answer() -> Vec<u8> {
    let stdin = rustix::stdio::stdin();
    let deadline = Instant::now() + WAIT;
    let mut answer = Vec::new();
    while !answered(&answer) {
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
        if left.is_zero() || !matches!(poll(&mut fds, Some(&timeout)), Ok(ready) if ready > 0) {
            break;
        }
        let mut bytes = [0; 256];
        match rustix::io::read(stdin, &mut bytes) {
            Ok(read) if read > 0 => answer.extend(&bytes[..read]),
            _ => break,
        }
    }
    answer
}

/// Whether `answer` holds the answer to the device attributes query,
/// `ESC [ ? … c`.
fn answered(answer: &[u8]) -> bool {
    (answer.windows(3).position(|bytes| bytes == b"\x1b[?"))
        .is_some_and(|start| answer[start..].contains(&b'c'))
}

/// The colour of a background answer, `ESC ] 11 ; rgb:RRRR/GGGG/BBBB`,
/// in `answer`.
pub(super) fn parse(answer: &[u8]) -> Option<Rgb> {
    let answer = String::from_utf8_lossy(answer);
    let (_, colour) = answer.split_once("]11;rgb:")?;
    let mut parts = colour
        .split(|character: char| !character.is_ascii_hexdigit())
        .take(3)
        .map(|part| u8::from_str_radix(part.get(..2)?, 16).ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

#[cfg(test)]
mod tests;
