//! The listening socket systemd passes to the service it activates, as
//! sd_listen_fds(3) describes.
use std::{
    env,
    os::{
        fd::{FromRawFd as _, OwnedFd},
        unix::net::UnixListener,
    },
};

use anyhow::{Context as _, Result, ensure};
use rustix::{
    io::{FdFlags, fcntl_setfd},
    net::{AddressFamily, SocketType, sockopt},
};

const FIRST_PASSED: i32 = 3;

pub fn listener() -> Result<UnixListener> {
    let variable = |name| env::var(name).ok();
    ensure!(
        passed_one(
            std::process::id(),
            variable("LISTEN_PID").as_deref(),
            variable("LISTEN_FDS").as_deref(),
        ),
        "systemd starts the service through shoal-privileged.socket, which passes one socket"
    );
    // SAFETY: systemd opened this descriptor for this process, and nothing
    // else in it takes it.
    adopted(unsafe { OwnedFd::from_raw_fd(FIRST_PASSED) })
}

fn passed_one(process: u32, addressee: Option<&str>, count: Option<&str>) -> bool {
    addressee.and_then(|pid| pid.parse().ok()) == Some(process) && count == Some("1")
}

fn adopted(socket: OwnedFd) -> Result<UnixListener> {
    let listens = sockopt::socket_acceptconn(&socket).context("read the passed socket")?;
    let kind = (
        sockopt::socket_domain(&socket)?,
        sockopt::socket_type(&socket)?,
    );
    ensure!(
        listens && kind == (AddressFamily::UNIX, SocketType::STREAM),
        "the passed socket is no listening Unix stream socket"
    );
    fcntl_setfd(&socket, FdFlags::CLOEXEC)?;
    Ok(socket.into())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn only_one_socket_for_this_process_counts() {
        assert!(passed_one(7, Some("7"), Some("1")));
        for (addressee, count) in [
            (None, None),
            (Some("7"), None),
            (Some("8"), Some("1")),
            (Some("7"), Some("0")),
            (Some("7"), Some("2")),
            (Some("x"), Some("1")),
        ] {
            assert!(!passed_one(7, addressee, count), "{addressee:?} {count:?}");
        }
    }

    #[test]
    fn a_passed_socket_must_listen() {
        let directory = tempfile::tempdir().unwrap();
        let listening = UnixListener::bind(directory.path().join("socket")).unwrap();
        let (connected, _peer) = UnixStream::pair().unwrap();

        assert!(adopted(listening.into()).is_ok());
        assert!(adopted(connected.into()).is_err());
    }
}
