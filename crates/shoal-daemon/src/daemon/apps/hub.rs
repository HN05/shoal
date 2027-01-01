use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_apps::{Holder, Watched, Watcher, frames};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    apps::store::AppScope,
    hub::link::Call,
    protocol::{AppMethod, Body, FrameBuffer, Response},
    scope_tokens::ScopeToken,
};
use tokio::net::UnixStream;

use crate::{
    daemon::{Manager, answer, relayed::Relayed},
    refusal::{Reason, Refusal},
};
use shoal_hub::{
    membership,
    streams::{Incoming, Outgoing},
};

impl Manager {
    pub(crate) async fn shares_through_hub(&self) -> Result<bool> {
        if self.hub.is_hub(self) {
            return Ok(false);
        }
        Ok(membership::load(&self.store.state()).is_some())
    }

    pub(crate) async fn app_request_at_hub(
        &self,
        method: AppMethod,
        device: Option<DeviceId>,
        bytes: Option<&[u8]>,
    ) -> Result<Incoming> {
        let data = bytes.map(<[u8]>::to_vec);
        let opened = async {
            let calls = self.hub.hub_calls().await?;
            let call = Call::App {
                method,
                device,
                data,
            };
            calls.stream(call).await
        };
        (opened.await).map_err(|error| Refusal::wrap(Reason::MachineUnreachable, error))
    }

    pub(crate) async fn refused_at_hub(
        &self,
        method: AppMethod,
        device: Option<DeviceId>,
    ) -> Result<Option<Body>> {
        let mut incoming = self.app_request_at_hub(method, device, None).await?;
        let mut answer = FrameBuffer::default();
        let read = async {
            while let Some(bytes) = incoming.next().await? {
                answer.extend(&bytes);
            }
            answer
                .take_value::<Response>()?
                .context("the hub sent no answer")
        };
        let response =
            (read.await).map_err(|error| Refusal::wrap(Reason::MachineUnreachable, error))?;
        Ok(match response.body {
            Body::Ok => None,
            body => Some(body),
        })
    }

    pub(crate) async fn relay_from_hub(
        &self,
        stream: UnixStream,
        (request_id, scope): (u64, Option<ScopeToken>),
        (method, device): (AppMethod, Option<DeviceId>),
        held: bool,
    ) -> Result<()> {
        let (mut reader, mut writer) = stream.into_split();
        let incoming = match self.app_request_at_hub(method, device, None).await {
            Ok(incoming) => incoming,
            Err(error) => {
                let body = answer::failure(&error);
                return answer::write_frames(&mut writer, Response::new(request_id, body)).await;
            }
        };
        let relayed = Relayed {
            manager: self,
            request_id,
            scope: scope.as_ref(),
            held,
        };
        relayed.relay(&mut reader, &mut writer, incoming).await
    }

    pub(crate) fn serve_app_request(
        self: &Arc<Self>,
        method: AppMethod,
        device: Option<DeviceId>,
        data: Option<Vec<u8>>,
        out: Outgoing,
    ) -> Result<()> {
        let holder = match (method.kept_in(), device) {
            (Some(AppScope::Shared), _) => Holder::Shared,
            (Some(AppScope::Device), Some(device)) => Holder::Device(device),
            (Some(AppScope::Device), None) => anyhow::bail!("a machine keeps its own entries"),
            (None, _) => anyhow::bail!("an app reads its config from the machine it runs on"),
        };
        let manager = self.clone();
        tokio::spawn(async move { manager.answer_on_link(holder, method, data, out).await });
        Ok(())
    }

    async fn answer_on_link(
        &self,
        holder: Holder,
        method: AppMethod,
        bytes: Option<Vec<u8>>,
        mut out: Outgoing,
    ) {
        if let AppMethod::WatchAppEntries { app, prefix, .. } = method {
            let watched = Watched {
                holder,
                app,
                prefix,
            };
            let mut link = Link { manager: self, out };
            let watched = self.apps.watch_entries(watched, &mut link).await;
            let error = watched.err().map(|error| format!("{error:#}"));
            return link.out.end(error).await;
        }
        // Held until the answer is written, so an update never exits
        // between a change and the answer that reports it.
        let Some(_operation) = self.gates.operation_unless_exiting().await else {
            let error = "the hub's daemon is restarting; try again once it is back";
            return out.end(Some(error.into())).await;
        };
        let bodies = match self.apps.answer_kept(holder, method, bytes).await {
            Ok(bodies) => bodies,
            Err(error) => vec![answer::failure(&error)],
        };
        let written = write_bodies(&mut out, bodies).await;
        out.end(written.err().map(|error| format!("{error:#}")))
            .await;
    }
}

async fn write_bodies(out: &mut Outgoing, bodies: Vec<Body>) -> Result<()> {
    for body in bodies {
        out.write(&frames(body)?).await?;
    }
    Ok(())
}

struct Link<'a> {
    manager: &'a Manager,
    out: Outgoing,
}

impl Watcher for Link<'_> {
    async fn send(&mut self, body: Body) -> Result<bool> {
        let Some(_operation) = self.manager.gates.try_operation() else {
            return Ok(false);
        };
        Ok(self.out.write(&frames(body)?).await.is_ok())
    }

    async fn gone(&mut self) {
        self.out.closed().await
    }
}

#[cfg(test)]
mod tests;
