//! A forwarded request is never forwarded again.
use shoal_daemon_base::callers::Caller;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context as _, Result, bail};
use shoal_protocol::{
    hub::routing::{Answered, Forwarded, Vouched},
    protocol::{Forwarding, Method, Request},
    scope_tokens::ScopeToken,
};

use super::streams::{Answering, Incoming, Outgoing};
use crate::{Hub, daemon::Daemon};

#[derive(Default)]
pub(crate) struct Vouches(Mutex<HashMap<ScopeToken, Vouched>>);

pub struct Held<'a> {
    vouches: &'a Vouches,
    pub token: ScopeToken,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.vouches.lock().remove(&self.token);
    }
}

impl Vouches {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ScopeToken, Vouched>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self, caller: Vouched) -> Held<'_> {
        let token = ScopeToken::generate();
        self.lock().insert(token.clone(), caller);
        Held {
            vouches: self,
            token,
        }
    }

    pub(crate) fn caller(&self, token: &ScopeToken) -> Option<Vouched> {
        self.lock().get(token).cloned()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Hub {
    pub fn hold_vouch(&self, caller: Vouched) -> Held<'_> {
        self.vouches.hold(caller)
    }

    pub fn vouches_held(&self) -> usize {
        self.vouches.lock().len()
    }
}

impl Hub {
    pub async fn serve_forwarded(
        &self,
        daemon: &dyn Daemon,
        request: Forwarded,
    ) -> Result<Answered> {
        let Forwarded { caller, method, .. } = request;
        let method: Method =
            serde_json::from_value(method).context("unreadable forwarded request")?;
        answers_forwarded(&method)?;
        let held = self.vouches.hold(caller);
        let request = Request {
            scope: Some(held.token.clone()),
            ..Request::new(method)
        };
        let frames = daemon.dispatch().answer(request).await;
        drop(held);
        Ok(Answered { frames: frames? })
    }

    pub fn serve_streamed(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        request: Forwarded,
        answering: Answering,
    ) -> Result<()> {
        let Forwarded { caller, method, .. } = request;
        let method: Method =
            serde_json::from_value(method).context("unreadable forwarded request")?;
        let ends = answering.streams(duplex_method(&method)?);
        let (hub, daemon) = (self.clone(), daemon.clone());
        tokio::spawn(async move { hub.stream_answer(&*daemon, caller, method, ends).await });
        Ok(())
    }

    /// The token stands for `caller` only until the answer starts, once the
    /// request was decided. Otherwise what the caller's machine vouched then
    /// would outlast what it vouches for its later requests. The daemon checks
    /// those against the scope as the answer goes on.
    async fn stream_answer(
        &self,
        daemon: &dyn Daemon,
        caller: Vouched,
        method: Method,
        (mut out, up): (Outgoing, Option<Incoming>),
    ) {
        // The link call that asked for it ends once the answer starts.
        let _span = shoal_protocol::profile::span("stream", || method.name());
        let held = self.vouches.hold(caller);
        let request = Request {
            scope: Some(held.token.clone()),
            ..Request::new(method)
        };
        let started = Box::new(move || drop(held));
        let streamed = daemon
            .dispatch()
            .stream(request, &mut out, up, started)
            .await;
        out.end(streamed.err().map(|error| format!("{error:#}")))
            .await;
    }

    pub fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        Some(match self.vouches.caller(token)? {
            Vouched::User => Caller::root().clone(),
            Vouched::Device(device) => Caller::device(device),
            Vouched::Space(space) => Caller::vouched_for(space),
        })
    }
}

pub(super) fn duplex(request: &Forwarded) -> Result<bool> {
    let method: Method =
        serde_json::from_value(request.method.clone()).context("unreadable forwarded request")?;
    duplex_method(&method)
}

fn duplex_method(method: &Method) -> Result<bool> {
    let forwarding = match method {
        Method::Operation(operation) => operation.forwarding(),
        _ => Forwarding::Never,
    };
    match forwarding {
        Forwarding::Streamed => Ok(false),
        Forwarding::Duplex => Ok(true),
        _ => bail!("only a request whose answer goes on is answered on a stream"),
    }
}

/// A streamed answer, collected here, would never end.
fn answers_forwarded(method: &Method) -> Result<()> {
    let Method::Operation(operation) = method else {
        bail!("this request runs only on the machine of the space it acts on");
    };
    match operation.forwarding() {
        Forwarding::Online | Forwarding::Reported | Forwarding::Queued => Ok(()),
        Forwarding::Streamed | Forwarding::Duplex => {
            bail!("this request's answer goes on, so it comes only on a stream")
        }
        Forwarding::Never => bail!("this request runs only on the machine of the space it acts on"),
    }
}

#[cfg(test)]
mod tests;
