use std::time::Duration;

use anyhow::{Context as _, Result};
use shoal_protocol::protocol::{self, Body, Method, Request};
use tokio::{
    io::{AsyncBufRead, BufReader},
    net::unix::{OwnedReadHalf, OwnedWriteHalf},
};

use super::{Daemon, DaemonWait, answered, connect, reply, request_to};
use crate::clock::timeout;

/// [`open_buffered`] with the socket split, so a task can own the receive
/// half. `limit` bounds the daemon's silence before each frame of its reply.
/// Dropping the send half shuts the socket for writing, which the daemon
/// reads as the end, even while a task holds the receive half.
pub(crate) async fn open_split(
    daemon: &impl Daemon,
    method: impl Into<Method>,
    limit: Duration,
) -> Result<(BufReader<OwnedReadHalf>, OwnedWriteHalf, Body)> {
    let request = request_to(daemon, method);
    let mut waiting = DaemonWait::default();
    loop {
        let mut reached = None;
        let sent = async {
            let (reader, mut writer) = connect(daemon.endpoint())
                .await?
                .into_socket()?
                .into_split();
            reached = waiting.reached(daemon.endpoint());
            protocol::write(&mut writer, &request).await?;
            let mut reader = BufReader::new(reader);
            let body = reply_kept_alive(&mut reader, &request, limit).await?;
            if let Ok(body) = &body {
                daemon.endpoint().heard(body).await;
            }
            Ok((reader, writer, body))
        };
        // Only a reply, not the daemon's silence, is a refusal to retry.
        let sent: Result<_> = match sent.await {
            Ok((reader, writer, Ok(body))) => Ok((reader, writer, body)),
            Ok((_, _, Err(error))) => Err(error),
            Err(error) if waiting.gap(&error, reached.as_ref()) => Err(error),
            Err(error) => return Err(error),
        };
        match sent {
            Ok((reader, writer, body)) => {
                match waiting.held_back(daemon.endpoint(), &request, body) {
                    Some(body) => return Ok((reader, writer, answered(&request, body))),
                    None => waiting.pause().await?,
                }
            }
            Err(error) => {
                (waiting.retry(&request, error, reached)).await?;
            }
        }
    }
}

async fn reply_kept_alive(
    stream: &mut (impl AsyncBufRead + Unpin),
    request: &Request,
    limit: Duration,
) -> Result<Result<Body>> {
    loop {
        let replied = timeout(limit, reply(stream, request))
            .await
            .with_context(|| format!("the daemon sent nothing for {} seconds", limit.as_secs()))?;
        if !matches!(replied, Ok(Body::Keepalive)) {
            return Ok(replied);
        }
    }
}
