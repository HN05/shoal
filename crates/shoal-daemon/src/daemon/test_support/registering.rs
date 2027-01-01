//! A wrapper's connection to the daemon while it registers an execution.
use crate::daemon::Manager;
use crate::daemon::execution_connection::{ExecutionContext, execute};
use crate::protocol::{self, Body, Control, Response};
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

pub(crate) async fn read<T: serde::de::DeserializeOwned>(stream: &mut BufReader<UnixStream>) -> T {
    guard("the daemon's message", protocol::read(stream))
        .await
        .unwrap()
}

/// A store whose thread does nothing until it is released. Reads wait for it
/// too, since a write is queued before them.
pub(crate) struct StalledStore {
    release: std::sync::mpsc::Sender<()>,
    stalled: JoinHandle<Result<()>>,
}

impl StalledStore {
    pub(crate) async fn stall(manager: &Manager) -> Self {
        let (entered, stalling) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        let write = (manager.store)
            .try_queue_write(move |_| {
                let _ = entered.send(());
                let _ = released.recv();
                Ok(())
            })
            .expect("the store takes the stalling write");
        let stalled = tokio::spawn(write);
        guard("the store's stall", stalling).await.unwrap();
        Self { release, stalled }
    }

    pub(crate) async fn release(self) {
        self.release.send(()).unwrap();
        guard("the stalled write's end", self.stalled)
            .await
            .unwrap()
            .unwrap();
    }
}

/// The daemon's reply to a wrapper that registers an execution, and their
/// connection. Keep `wrapper_side` until `executing` ends: the daemon's
/// writes fail without it.
pub(crate) struct Registered {
    pub(crate) reply: Body,
    pub(crate) wrapper_side: BufReader<UnixStream>,
    pub(crate) executing: JoinHandle<Result<()>>,
}

impl Registered {
    /// The reply, once it ended the execution as the daemon's last message.
    pub(crate) async fn final_reply(mut self) -> Body {
        guard("the execution's end", self.executing)
            .await
            .unwrap()
            .unwrap();
        let mut rest = Vec::new();
        guard(
            "the connection's close",
            self.wrapper_side.read_to_end(&mut rest),
        )
        .await
        .unwrap();
        assert!(rest.is_empty(), "{}", String::from_utf8_lossy(&rest));
        self.reply
    }
}

pub(crate) async fn register(
    manager: &Arc<Manager>,
    request_id: u64,
    context: ExecutionContext,
) -> Registered {
    Registering::start(manager, request_id, context)
        .await
        .replied()
        .await
}

/// [`register`], for a registration that outlasts a keepalive.
pub(crate) async fn register_slowly(
    manager: &Arc<Manager>,
    request_id: u64,
    context: ExecutionContext,
) -> Registered {
    let store = StalledStore::stall(manager).await;
    let mut registering = Registering::start(manager, request_id, context).await;
    // The paused clock reaches the keepalive while the store stalls.
    tokio::time::pause();
    let first = registering.response().await;
    tokio::time::resume();
    assert!(matches!(first, Body::Keepalive), "{first:?}");
    store.release().await;
    registering.replied().await
}

struct Registering {
    request_id: u64,
    wrapper_side: BufReader<UnixStream>,
    executing: JoinHandle<Result<()>>,
}

impl Registering {
    async fn start(manager: &Arc<Manager>, request_id: u64, context: ExecutionContext) -> Self {
        let (client, server) = UnixStream::pair().unwrap();
        let executing = tokio::spawn(execute(
            server,
            request_id,
            manager.agents.clone(),
            manager.clone(),
            context,
            manager.gates.owned_operation().await,
        ));
        Self {
            request_id,
            wrapper_side: BufReader::new(client),
            executing,
        }
    }

    async fn replied(mut self) -> Registered {
        let reply = loop {
            match self.response().await {
                Body::Keepalive => {}
                reply => break reply,
            }
        };
        Registered {
            reply,
            wrapper_side: self.wrapper_side,
            executing: self.executing,
        }
    }

    async fn response(&mut self) -> Body {
        let response: Response = read(&mut self.wrapper_side).await;
        assert_eq!(response.id, self.request_id);
        response.body
    }
}

/// Reads the acknowledgement of the child's start, past the keepalives the
/// daemon sends while it records the start.
pub(crate) async fn read_started(wrapper_side: &mut BufReader<UnixStream>) {
    loop {
        match read(wrapper_side).await {
            Control::Keepalive => {}
            Control::Started => return,
            control => panic!("expected the start's acknowledgement, got {control:?}"),
        }
    }
}
