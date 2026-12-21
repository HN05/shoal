use anyhow::{Context as _, Result};
use shoal_protocol::{files::FileBytes, protocol::Body};
use std::io::Read;
use tokio::{net::UnixStream, sync::mpsc};

use shoal_daemon_base::{
    frames::{self, OperationGuard},
    gates::Gates,
};

pub async fn stream_bytes(
    gates: &Gates,
    stream: UnixStream,
    id: u64,
    source: impl Read + Send + 'static,
    startup: OperationGuard,
) -> Result<()> {
    let (mut reader, writer) = stream.into_split();
    let mut client = frames::Frames::new(gates, writer, id);
    drop(startup);
    let mut frames = read_frames(source);
    loop {
        let frame = tokio::select! {
            frame = frames.recv() => frame.context("the file's reader ended")??,
            () = frames::hangup(&mut reader) => return Ok(()),
        };
        let end = frame == FileBytes::End;
        if !client.send(Body::FileBytes(frame)).await? || end {
            return Ok(());
        }
    }
}

fn read_frames(mut source: impl Read + Send + 'static) -> mpsc::Receiver<Result<FileBytes>> {
    let (sender, frames) = mpsc::channel(1);
    tokio::task::spawn_blocking(move || {
        let mut buffer = vec![0; frames::CHUNK];
        loop {
            let frame = match source.read(&mut buffer) {
                Ok(0) => Ok(FileBytes::End),
                Ok(read) => Ok(FileBytes::data(&buffer[..read])),
                Err(error) => Err(anyhow::Error::from(error).context("read a file")),
            };
            let last = !matches!(frame, Ok(FileBytes::Data(_)));
            if sender.blocking_send(frame).is_err() || last {
                return;
            }
        }
    });
    frames
}
