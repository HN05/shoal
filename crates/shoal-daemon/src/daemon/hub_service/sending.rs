use std::path::Path;

use anyhow::{Result, bail};
use shoal_protocol::protocol::{Body, FrameBuffer, Response};

use super::{Incoming, Outgoing};

pub(crate) async fn deliver_file(
    file: &Path,
    incoming: Incoming,
    outgoing: Outgoing,
) -> Result<Body> {
    let mut answers = Answers::new(incoming);
    answers.next().await?;
    let sending = async move {
        let mut outgoing = outgoing;
        if outgoing.write_file(file).await.is_ok() {
            outgoing.end(None).await;
        }
    };
    let answer = answers.next();
    tokio::pin!(answer);
    tokio::select! {
        answer = &mut answer => return answer,
        () = sending => {}
    }
    answer.await
}

struct Answers {
    incoming: Incoming,
    read: FrameBuffer,
}

impl Answers {
    fn new(incoming: Incoming) -> Self {
        Self {
            incoming,
            read: FrameBuffer::default(),
        }
    }

    async fn next(&mut self) -> Result<Body> {
        loop {
            if let Some(response) = self.read.take_value::<Response>()? {
                if !matches!(response.body, Body::Keepalive) {
                    return response.body.into_result();
                }
                continue;
            }
            match self.incoming.next().await? {
                Some(bytes) => self.read.extend(&bytes),
                None => bail!("the other machine's daemon ended the stream unanswered"),
            }
        }
    }
}
