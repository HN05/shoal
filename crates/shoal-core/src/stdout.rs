//! Standard output for command results. Rust ignores SIGPIPE, so a reader that
//! closes early, such as `head`, turns the next write into an error that
//! `println!` panics on. These writes end the command quietly instead, with the
//! status a shell reports for a process SIGPIPE ended, as `git log | head` does.

use std::io::{self, StdoutLock, Write};
use std::os::fd::{AsFd, BorrowedFd};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

pub const CLOSED_STATUS: i32 = 141;

#[macro_export]
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::stdout::print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! outln {
    () => {
        $crate::stdout::print(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::stdout::print(format_args!("{}\n", format_args!($($arg)*)))
    };
}

/// A write that failed because stdout's reader has gone. The CLI ends with
/// [`CLOSED_STATUS`] and no message once the error has unwound its command,
/// so cleanup such as dropping a temporary export still runs.
#[derive(Debug)]
pub struct StdoutClosed;

impl std::fmt::Display for StdoutClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stdout closed")
    }
}

impl std::error::Error for StdoutClosed {}

/// The macros cannot return an error, so a closed reader ends the process here.
pub fn print(arguments: std::fmt::Arguments<'_>) {
    match io::stdout().lock().write_fmt(arguments) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
            std::process::exit(CLOSED_STATUS)
        }
        Err(error) => panic!("failed printing to stdout: {error}"),
    }
}

pub fn write<T>(
    write: impl FnOnce(&mut StdoutLock<'static>) -> io::Result<T>,
) -> anyhow::Result<T> {
    write(&mut io::stdout().lock()).map_err(|error| match error.kind() {
        io::ErrorKind::BrokenPipe => StdoutClosed.into(),
        _ => error.into(),
    })
}

pub fn flush() -> anyhow::Result<()> {
    write(|stdout| stdout.flush())
}

/// Fails once stdout's reader has gone, so that a command which waits a
/// long time between writes ends with its caller.
pub fn check_open() -> anyhow::Result<()> {
    match has_reader(io::stdout().as_fd()) {
        true => Ok(()),
        false => Err(StdoutClosed.into()),
    }
}

fn has_reader(output: BorrowedFd<'_>) -> bool {
    // macOS reports a closed pipe only to a poll that asks for something.
    let mut polled = [PollFd::from_borrowed_fd(output, PollFlags::OUT)];
    let gone = PollFlags::ERR | PollFlags::HUP;
    match poll(&mut polled, Some(&Timespec::default())) {
        Ok(_) => !polled[0].revents().intersects(gone),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_has_a_reader_until_its_other_end_closes() {
        let (reader, writer) = io::pipe().unwrap();
        assert!(has_reader(writer.as_fd()));
        drop(reader);
        assert!(!has_reader(writer.as_fd()));
    }

    #[test]
    fn a_file_always_has_a_reader() {
        let file = tempfile::tempfile().unwrap();
        assert!(has_reader(file.as_fd()));
    }
}
