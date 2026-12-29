//! One message on the socket: its length in four bytes, big-endian, then its
//! JSON. Every release frames messages alike, so that sides of different
//! releases can name their versions.
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

pub const MAX_FRAME: usize = 8 * 1024;

pub fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = usize::try_from(u32::from_be_bytes(length)).unwrap_or(usize::MAX);
    if length > MAX_FRAME {
        return Err(oversized(length));
    }
    let mut message = vec![0; length];
    from.read_exact(&mut message)?;
    Ok(message)
}

pub fn write_frame(to: &mut impl Write, message: &[u8]) -> io::Result<()> {
    to.write_all(&framed(message)?)
}

pub(crate) fn framed(message: &[u8]) -> io::Result<Vec<u8>> {
    let length = u32::try_from(message.len()).unwrap_or(u32::MAX);
    if message.len() > MAX_FRAME {
        return Err(oversized(message.len()));
    }
    Ok([&length.to_be_bytes(), message].concat())
}

fn oversized(length: usize) -> io::Error {
    let message = format!("a message of {length} bytes exceeds {MAX_FRAME}");
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// A stream whose reads and writes all end by one deadline, however slowly
/// the peer sends.
pub struct Timed<'a> {
    stream: &'a UnixStream,
    deadline: Instant,
}

impl<'a> Timed<'a> {
    pub fn new(stream: &'a UnixStream, limit: Duration) -> Self {
        Self::until(stream, Instant::now() + limit)
    }

    pub(crate) fn until(stream: &'a UnixStream, deadline: Instant) -> Self {
        Self { stream, deadline }
    }

    fn remaining(&self) -> io::Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        match remaining.is_zero() {
            true => Err(io::ErrorKind::TimedOut.into()),
            false => Ok(remaining),
        }
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buffer)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
