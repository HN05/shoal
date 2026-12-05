use std::{io::Write, os::fd::AsFd};

use super::*;

#[test]
fn an_open_input_is_readable_once_written_and_once_closed() -> std::io::Result<()> {
    let (reader, mut writer) = std::io::pipe()?;
    assert!(!readable_within(reader.as_fd(), Duration::from_millis(50)));
    writer.write_all(b"{}")?;
    assert!(readable_within(reader.as_fd(), Duration::from_secs(10)));
    let (reader, writer) = std::io::pipe()?;
    drop(writer);
    assert!(readable_within(reader.as_fd(), Duration::from_secs(10)));
    Ok(())
}
