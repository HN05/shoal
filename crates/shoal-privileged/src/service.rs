//! The socket's side of the service: whom a connection belongs to, what it
//! asks and how long the service waits for the next.
use std::{
    io,
    os::unix::net::{UnixListener, UnixStream},
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    net::sockopt,
};
use serde::Deserialize;
use shoal_privileged_protocol::{
    Answer, Ask, Asked, Refusal, Replied, Timed, VERSION, read_frame, write_frame,
};

use crate::{
    callers::{Callers, Place},
    operations::Operations,
    runs::Runs,
};

/// How long a caller may take to send its request, and to take the answer.
const TRANSFER_LIMIT: Duration = Duration::from_secs(5);
/// A refusal fits the socket's buffer, so sending it waits for nobody.
const REFUSAL_LIMIT: Duration = Duration::from_millis(100);

pub struct Service<O> {
    runs: Arc<Runs<O>>,
    callers: Callers,
}

impl<O: Operations> Service<O> {
    pub fn new(runs: Runs<O>) -> Self {
        Self {
            runs: Arc::new(runs),
            callers: Callers::default(),
        }
    }

    /// Settle what an earlier process left while serving `listener` until no
    /// caller came for `idle` and no record needs this process. A caller
    /// that connects as this returns waits in the socket, which activates
    /// the next process.
    pub fn serve(&self, listener: &UnixListener, idle: Duration) -> Result<()> {
        self.recover()?;
        listener.set_nonblocking(true)?;
        loop {
            if readable(listener, idle)? {
                self.accept(listener)?;
            } else if self.callers.none() && !self.runs.obliged() {
                return Ok(());
            }
        }
    }

    /// Each user's runs recover beside the callers, so that a slow one holds up
    /// only its own user.
    fn recover(&self) -> Result<()> {
        for uid in self.runs.users()? {
            if let Some(place) = self.callers.admit(uid) {
                self.apart(uid, place, move |runs| {
                    if let Err(refusal) = runs.recover(uid) {
                        eprintln!("shoal-privileged: runs of user {uid} wait: {refusal:?}");
                    }
                });
            }
        }
        Ok(())
    }

    fn accept(&self, listener: &UnixListener) -> Result<()> {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error).context("accept a caller"),
        };
        match self.admit(&stream) {
            Ok((uid, place)) => self.answer_apart(stream, uid, place),
            Err(refusal) => refuse(&stream, refusal),
        }
        Ok(())
    }

    /// The caller's user, which the kernel recorded as it connected, and its
    /// place. Everything it says is read only after this.
    fn admit(&self, stream: &UnixStream) -> Result<(u32, Place), Refusal> {
        let peer = sockopt::socket_peercred(stream).map_err(|_| Refusal::Denied)?;
        let uid = peer.uid.as_raw();
        self.runs.authorize(uid)?;
        let place = self.callers.admit(uid).ok_or(Refusal::Busy)?;
        Ok((uid, place))
    }

    fn answer_apart(&self, stream: UnixStream, uid: u32, place: Place) {
        // Without a thread, the connection closes and the caller tries again.
        self.apart(uid, place, move |runs| {
            let mut timed = Timed::new(&stream, TRANSFER_LIMIT);
            // A caller that sends no whole message gets no answer.
            if let Ok(request) = read_frame(&mut timed) {
                let answer = answer(runs, uid, &request);
                reply(&stream, TRANSFER_LIMIT, answer);
            }
        });
    }

    /// Do `work` for `uid` on a thread of its own, which keeps `place`.
    fn apart(&self, uid: u32, place: Place, work: impl FnOnce(&Runs<O>) + Send + 'static) {
        let runs = self.runs.clone();
        let working = move || {
            let _place = place;
            work(&runs);
        };
        if let Err(error) = thread::Builder::new().spawn(working) {
            eprintln!("shoal-privileged: start a thread for user {uid}: {error}");
        }
    }
}

fn readable(listener: &UnixListener, limit: Duration) -> Result<bool> {
    let limit = Timespec::try_from(limit).context("an idle time out of range")?;
    match poll(&mut [PollFd::new(listener, PollFlags::IN)], Some(&limit)) {
        Ok(ready) => Ok(ready > 0),
        Err(Errno::INTR) => Ok(true),
        Err(error) => Err(error).context("wait for a caller"),
    }
}

fn answer<O: Operations>(runs: &Runs<O>, uid: u32, request: &[u8]) -> Answer {
    let answer = match understood::<O::Request>(request) {
        Ok(Ask::Status) => runs.status(uid),
        Ok(Ask::Perform(run)) => runs.perform(uid, run),
        Err(refusal) => Err(refusal),
    };
    answer.unwrap_or_else(Answer::Refused)
}

/// Any release may ask for the status. Nothing else of a request is read
/// before its version matches.
fn understood<'a, Q: Deserialize<'a>>(request: &'a [u8]) -> Result<Ask<Q>, Refusal> {
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Stable {
        Status,
    }
    let malformed = |error: serde_json::Error| Refusal::Malformed(error.to_string());
    let asked: Asked<&serde_json::value::RawValue> =
        serde_json::from_slice(request).map_err(malformed)?;
    match serde_json::from_str(asked.ask.get()) {
        Ok(Stable::Status) => Ok(Ask::Status),
        Err(_) if asked.version != VERSION => Err(Refusal::Incompatible),
        Err(_) => serde_json::from_str(asked.ask.get()).map_err(malformed),
    }
}

fn refuse(stream: &UnixStream, refusal: Refusal) {
    reply(stream, REFUSAL_LIMIT, Answer::Refused(refusal));
}

/// A caller that is gone finds how its run ended by asking for it again.
fn reply(stream: &UnixStream, limit: Duration, answer: Answer) {
    let version = VERSION.to_owned();
    if let Ok(reply) = serde_json::to_vec(&Replied { version, answer }) {
        let _ = write_frame(&mut Timed::new(stream, limit), &reply);
    }
}

#[cfg(test)]
mod tests;
