use std::time::Duration;

use anyhow::Result;
use shoal_protocol::{
    protocol::QueueMethod,
    runs::{AdmissionFrame, AdmitAs, CommandKey, Configured, RunReport},
    space_names::SpaceSelector,
    time::UnixTime,
};

use crate::connection::{Daemon, open_split};

const ADMISSION_REPLY: Duration = Duration::from_secs(60);

pub struct CommandAdmission {
    frames: tokio::sync::mpsc::Receiver<Result<AdmissionFrame>>,
    writer: tokio::net::unix::OwnedWriteHalf,
}

impl CommandAdmission {
    pub async fn request(
        daemon: &impl Daemon,
        space: SpaceSelector,
        (command, configured): (CommandKey, Option<Configured>),
        now: bool,
        (admit_as, arrived_at): (AdmitAs, UnixTime),
    ) -> Result<Self> {
        let method = QueueMethod::AdmitCommand {
            space,
            command,
            configured,
            now,
            admit_as,
            arrived_at: Some(arrived_at),
        };
        let (reader, writer, body) = open_split(daemon, method, ADMISSION_REPLY).await?;
        body.into_result()?;
        Ok(Self {
            frames: admission_frames(reader),
            writer,
        })
    }

    /// The daemon's next frame. Cancelling it, as `tokio::select!` does,
    /// loses none.
    pub async fn frame(&mut self) -> Result<AdmissionFrame> {
        self.frames
            .recv()
            .await
            .unwrap_or_else(|| Err(anyhow::anyhow!("the daemon closed the admission")))
    }

    pub async fn report(&mut self, report: RunReport) -> Result<()> {
        shoal_protocol::protocol::write(&mut self.writer, &report).await
    }
}

fn admission_frames(
    mut reader: tokio::io::BufReader<tokio::net::unix::OwnedReadHalf>,
) -> tokio::sync::mpsc::Receiver<Result<AdmissionFrame>> {
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            let frame = shoal_protocol::protocol::read(&mut reader).await;
            let failed = frame.is_err();
            if sender.send(frame).await.is_err() || failed {
                break;
            }
        }
    });
    receiver
}
