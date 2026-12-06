use rustix::fs::OFlags;
use shoal_core::test_support::Pty;
use std::fs::File;

/// A nonblocking master for transcript collection and a slave for test-selected
/// stdio streams. Keep a slave handle alive while draining output on macOS.
pub fn open() -> (File, File) {
    let Pty { master, slave, .. } = Pty::open();
    let flags = rustix::fs::fcntl_getfl(&master).unwrap();
    rustix::fs::fcntl_setfl(&master, flags | OFlags::NONBLOCK).unwrap();
    (master, slave)
}
