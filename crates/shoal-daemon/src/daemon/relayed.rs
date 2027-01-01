use anyhow::Result;
use shoal_protocol::{
    protocol::{self, Body, ErrorCode, FrameBuffer, Response},
    scope_tokens::ScopeToken,
};
use tokio::io::{AsyncRead, AsyncWrite};

use super::{Manager, answer, hub_service::Incoming};

mod duplex;
use crate::refusal::{Reason, Refusal};

const SCOPE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

pub(super) struct Relayed<'a> {
    pub manager: &'a Manager,
    pub request_id: u64,
    pub scope: Option<&'a ScopeToken>,
    pub held: bool,
}

impl Relayed<'_> {
    pub(super) async fn relay(
        &self,
        reader: &mut (impl AsyncRead + Unpin),
        writer: &mut (impl AsyncWrite + Unpin),
        mut incoming: Incoming,
    ) -> Result<()> {
        let mut frames = Frames::default();
        let mut scope_check = tokio::time::interval(SCOPE_CHECK_INTERVAL);
        loop {
            let bytes = tokio::select! {
                bytes = incoming.next() => bytes,
                _ = scope_check.tick() => {
                    if self.manager.coordination.still_scoped(self.manager, self.scope).await? {
                        continue;
                    }
                    return self.refuse_scope(writer).await;
                }
                () = answer::hangup(reader) => return Ok(()),
            };
            let bytes = match bytes {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Ok(()),
                Err(error) => {
                    let error = error.context("the other machine's answer broke off");
                    let error = Refusal::wrap(Reason::MachineUnreachable, error);
                    let failure = body_frame(self.request_id, answer::failure(&error));
                    return self.write(writer, vec![failure]).await.map(drop);
                }
            };
            if !self
                .manager
                .coordination
                .still_scoped(self.manager, self.scope)
                .await?
            {
                return self.refuse_scope(writer).await;
            }
            if !self.write(writer, frames.take(&bytes)?).await? {
                return Ok(());
            }
        }
    }

    async fn refuse_scope(&self, writer: &mut (impl AsyncWrite + Unpin)) -> Result<()> {
        let body = Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
        let refusal = vec![body_frame(self.request_id, body)];
        self.write(writer, refusal).await.map(drop)
    }

    async fn write(
        &self,
        writer: &mut (impl AsyncWrite + Unpin),
        frames: Vec<Response>,
    ) -> Result<bool> {
        let _operation = match self.held {
            true => None,
            false => match self.manager.gates.try_operation() {
                Some(operation) => Some(operation),
                None => return Ok(false),
            },
        };
        for mut frame in frames {
            frame.id = self.request_id;
            protocol::write(writer, &frame).await?;
        }
        Ok(true)
    }
}

fn body_frame(request_id: u64, body: Body) -> Response {
    Response::new(request_id, body)
}

#[derive(Default)]
struct Frames(FrameBuffer);

impl Frames {
    fn take(&mut self, bytes: &[u8]) -> Result<Vec<Response>> {
        self.0.extend(bytes);
        let mut frames = Vec::new();
        while let Some(frame) = self.0.take_value()? {
            frames.push(frame);
        }
        Ok(frames)
    }
}
