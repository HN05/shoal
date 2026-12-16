use super::super::{Identity, Image, alive, platform};
use anyhow::Result;
use std::time::{Duration, Instant};

pub(in crate::process::identity) enum Visibility<T> {
    Environment(T),
    Empty,
    Unreadable,
    Gone,
}

impl<T> Visibility<T> {
    pub(in crate::process::identity) fn checked(self, identity: &Identity) -> Result<Self> {
        Ok(if alive(identity)? { self } else { Self::Gone })
    }
}

type Entries = Vec<Vec<u8>>;

pub(in crate::process::identity) fn visibility(
    identity: &Identity,
    deadline: Instant,
) -> Result<Visibility<Entries>> {
    visibility_with(identity, deadline, platform::environment)
}

pub(in crate::process::identity) fn visibility_with(
    identity: &Identity,
    deadline: Instant,
    mut environment: impl FnMut(u32) -> Result<Entries>,
) -> Result<Visibility<Entries>> {
    settle(identity.pid, deadline, || {
        match environment(identity.pid) {
            Ok(entries) if entries.is_empty() => Visibility::Empty,
            Ok(entries) => Visibility::Environment(entries),
            Err(_) => Visibility::Unreadable,
        }
        .checked(identity)
    })
}

// Linux reports an empty environment during exec and after a process releases
// its memory. Only a second read after the image settles can confirm it.
pub(in crate::process::identity) fn settle<T>(
    pid: u32,
    deadline: Instant,
    mut read: impl FnMut() -> Result<Visibility<T>>,
) -> Result<Visibility<T>> {
    use Visibility::{Empty, Environment, Gone, Unreadable};
    let retry_refusal = || platform::REFUSED_WHILE_LOADING && Instant::now() < deadline;
    loop {
        match read()? {
            visible @ (Environment(_) | Gone) => return Ok(visible),
            // Without CAP_SYS_PTRACE, Linux refuses an exiting process's
            // environment. A refusal also hides env_end, so never wait on it.
            Unreadable => match platform::image(pid)? {
                Image::Ended => return Ok(Gone),
                _ if retry_refusal() => {}
                _ => return Ok(Unreadable),
            },
            Empty => match platform::image(pid)? {
                Image::Ended => return Ok(Gone),
                Image::Loading if Instant::now() < deadline => {}
                Image::Loading => return Ok(Unreadable),
                Image::Settled => match read()? {
                    Unreadable if retry_refusal() => {}
                    confirmed => return Ok(confirmed),
                },
            },
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
