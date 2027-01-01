use anyhow::{Result, bail};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use shoal_protocol::protocol::{FrameBuffer, Response};

use super::{Relayed, body_frame};
use crate::{
    daemon::{
        answer,
        hub_service::{Incoming, Outgoing},
    },
    refusal::{Reason, Refusal},
};

const READ_BYTES: usize = 64 << 10;

impl Relayed<'_> {
    pub(in crate::daemon) async fn relay_duplex(
        &self,
        stream: UnixStream,
        mut incoming: Incoming,
        outgoing: Outgoing,
    ) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        let Some(after) = self.answer(&mut incoming, &mut writer).await? else {
            return Ok(());
        };
        tokio::select! {
            _ = pass_down(after, incoming, writer) => {}
            Err(_) = pass_up(reader, outgoing) => {}
            () = self.scope_revoked() => {}
        }
        Ok(())
    }

    async fn answer(
        &self,
        incoming: &mut Incoming,
        writer: &mut OwnedWriteHalf,
    ) -> Result<Option<Vec<u8>>> {
        match answer_frame(incoming).await {
            Ok((frame, after)) => Ok(self.write(writer, vec![frame]).await?.then_some(after)),
            Err(error) => {
                let error = error.context("the other machine's answer broke off");
                let error = Refusal::wrap(Reason::MachineUnreachable, error);
                let failure = body_frame(self.request_id, answer::failure(&error));
                self.write(writer, vec![failure]).await?;
                Ok(None)
            }
        }
    }

    async fn scope_revoked(&self) {
        let mut checks = tokio::time::interval(super::SCOPE_CHECK_INTERVAL);
        loop {
            checks.tick().await;
            if let Ok(false) = self
                .manager
                .coordination
                .still_scoped(self.manager, self.scope)
                .await
            {
                return;
            }
        }
    }
}

async fn answer_frame(incoming: &mut Incoming) -> Result<(Response, Vec<u8>)> {
    let mut read = FrameBuffer::default();
    loop {
        if let Some(frame) = read.take_value()? {
            return Ok((frame, read.into_rest()));
        }
        match incoming.next().await? {
            Some(bytes) => read.extend(&bytes),
            None => bail!("it ended before its first frame"),
        }
    }
}

async fn pass_down(
    after: Vec<u8>,
    mut incoming: Incoming,
    mut writer: OwnedWriteHalf,
) -> Result<()> {
    writer.write_all(&after).await?;
    while let Some(bytes) = incoming.next().await? {
        writer.write_all(&bytes).await?;
    }
    Ok(())
}

/// Never resolves once the caller ends its side: what still comes down ends the
/// connection.
async fn pass_up(mut reader: OwnedReadHalf, mut outgoing: Outgoing) -> Result<()> {
    let mut bytes = vec![0; READ_BYTES];
    loop {
        let read = reader.read(&mut bytes).await?;
        if read == 0 {
            break;
        }
        if outgoing.write(&bytes[..read]).await.is_err() {
            return std::future::pending().await;
        }
    }
    outgoing.end(None).await;
    std::future::pending().await
}
