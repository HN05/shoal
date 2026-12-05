//! A pseudo-terminal for the tests of what the wrapper does to its
//! terminal.
use std::fs::File;

use rustix::{
    fs::{Mode, OFlags},
    pty::OpenptFlags,
};

/// A new terminal's device and the controller that answers it.
pub(in crate::execution) fn pair() -> (File, File) {
    let controller = rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::pty::grantpt(&controller).unwrap();
    rustix::pty::unlockpt(&controller).unwrap();
    let name = rustix::pty::ptsname(&controller, Vec::new()).unwrap();
    let flags = OFlags::RDWR | OFlags::NOCTTY;
    let device = rustix::fs::open(name.as_c_str(), flags, Mode::empty()).unwrap();
    (File::from(device), File::from(controller))
}
