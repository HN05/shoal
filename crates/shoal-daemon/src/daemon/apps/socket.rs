use std::sync::Arc;

use anyhow::Result;
use shoal_apps::{Holder, Watcher, Writing, ask_bytes};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    apps::store::AppScope,
    protocol::{AppMethod, Body, ErrorCode, Response},
    scope_tokens::ScopeToken,
};
use tokio::{
    io::{AsyncBufRead, AsyncWrite, BufReader},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use crate::daemon::{Manager, answer, relayed::Relayed};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Keeper {
    Here(Holder),
    Hub { device: Option<DeviceId> },
}

impl Manager {
    pub(crate) async fn answer_write(
        &self,
        stream: UnixStream,
        request_id: u64,
        keeper: Keeper,
        writing: Writing,
        scope: Option<ScopeToken>,
    ) -> Result<()> {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let holder = match keeper {
            Keeper::Here(holder) => holder,
            Keeper::Hub { device } => {
                let at_hub = self.write_at_hub(
                    &mut writer,
                    &mut reader,
                    (request_id, device),
                    writing,
                    scope.as_ref(),
                );
                return at_hub.await;
            }
        };
        let taken = (self.apps).take_write(&mut writer, &mut reader, request_id, holder, writing);
        let body = match taken.await {
            Ok(entry) => Body::AppEntry(entry),
            Err(error) => answer::failure(&error),
        };
        answer::write_frames(&mut writer, Response::new(request_id, body)).await
    }

    async fn write_at_hub(
        &self,
        writer: &mut (impl AsyncWrite + Unpin),
        reader: &mut (impl AsyncBufRead + Unpin),
        (request_id, device): (u64, Option<DeviceId>),
        writing: Writing,
        scope: Option<&ScopeToken>,
    ) -> Result<()> {
        let Writing { app, write, size } = writing;
        let method = AppMethod::WriteAppEntry {
            app,
            scope: match device {
                Some(_) => AppScope::Device,
                None => AppScope::Shared,
            },
            write,
            size,
        };
        let sent = async {
            if let Some(refusal) = self.refused_at_hub(method.clone(), device.clone()).await? {
                return Ok(Err(refusal));
            }
            let bytes = ask_bytes(writer, reader, request_id, size).await?;
            (self.app_request_at_hub(method, device, Some(&bytes)).await).map(Ok)
        };
        let incoming = match sent.await {
            Ok(Ok(incoming)) => incoming,
            Ok(Err(refusal)) => {
                return answer::write_frames(writer, Response::new(request_id, refusal)).await;
            }
            Err(error) => {
                let body = answer::failure(&error);
                return answer::write_frames(writer, Response::new(request_id, body)).await;
            }
        };
        let relayed = Relayed {
            manager: self,
            request_id,
            scope,
            held: true,
        };
        relayed.relay(reader, writer, incoming).await
    }
}

pub(crate) struct Socket {
    pub manager: Arc<Manager>,
    pub reader: OwnedReadHalf,
    pub writer: OwnedWriteHalf,
    pub request_id: u64,
    pub scope: Option<ScopeToken>,
}

impl Socket {
    pub(crate) fn new(
        manager: Arc<Manager>,
        stream: UnixStream,
        request_id: u64,
        scope: Option<ScopeToken>,
    ) -> Self {
        let (reader, writer) = stream.into_split();
        Self {
            manager,
            reader,
            writer,
            request_id,
            scope,
        }
    }

    async fn write(&mut self, body: Body) -> Result<()> {
        answer::write_frames(&mut self.writer, Response::new(self.request_id, body)).await
    }
}

impl Watcher for Socket {
    async fn send(&mut self, body: Body) -> Result<bool> {
        // A restarting daemon closes the watch instead, and the client
        // watches again on its replacement.
        let manager = self.manager.clone();
        let Some(_operation) = manager.gates.try_operation() else {
            return Ok(false);
        };
        if !manager
            .coordination
            .still_scoped(&*manager, self.scope.as_ref())
            .await?
        {
            let refused = Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
            self.write(refused).await?;
            return Ok(false);
        }
        self.write(body).await?;
        Ok(true)
    }

    async fn gone(&mut self) {
        answer::hangup(&mut self.reader).await
    }
}
