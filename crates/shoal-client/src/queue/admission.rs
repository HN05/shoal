use std::time::Duration;

use anyhow::Result;
use shoal_protocol::{
    protocol::QueueMethod,
    runs::{AdmissionFrame, AdmitAs, CommandKey, Configured, RunReport},
    space_names::SpaceSelector,
};

use crate::connection::{Daemon, open_split};

const ADMISSION_REPLY: Duration = Duration::from_secs(60);

pub struct CommandAdmission {
    frames: tokio::sync::mpsc::Receiver<Result<AdmissionFrame>>,
    writer: tokio::io::WriteHalf<crate::connection::Stream>,
}

impl CommandAdmission {
    pub async fn request(
        daemon: &impl Daemon,
        space: SpaceSelector,
        command: CommandKey,
        configured: Option<Configured>,
        now: bool,
        admit_as: AdmitAs,
    ) -> Result<Self> {
        let method = QueueMethod::AdmitCommand {
            space,
            command,
            configured,
            now,
            admit_as,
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
    mut reader: tokio::io::BufReader<tokio::io::ReadHalf<crate::connection::Stream>>,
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
