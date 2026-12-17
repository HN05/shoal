//! A worker tests drive: they write its output and choose its exit.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::io::{AsyncWriteExt, DuplexStream};

use super::Worker;
use crate::protocol::operations::Order;

static STARTED: LazyLock<Mutex<HashMap<String, Fake>>> = LazyLock::new(Default::default);

/// A started fake worker, by its operation's ID.
pub struct Fake {
    pub order: Order,
    pub env: Option<BTreeMap<String, String>>,
    pub token: Option<ScopeToken>,
    pub interrupted: Arc<AtomicBool>,
    stdout: DuplexStream,
    stderr: DuplexStream,
    exit: tokio::sync::oneshot::Sender<i32>,
}

pub(in crate::operations) fn start(
    order: &Order,
    env: Option<BTreeMap<String, String>>,
    token: Option<&ScopeToken>,
) -> Worker {
    let (stdout, stdout_end) = tokio::io::duplex(64 * 1024);
    let (stderr, stderr_end) = tokio::io::duplex(64 * 1024);
    let (exit, exited) = tokio::sync::oneshot::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    STARTED.lock().unwrap().insert(
        order.id.clone(),
        Fake {
            order: order.clone(),
            env,
            token: token.cloned(),
            interrupted: interrupted.clone(),
            stdout,
            stderr,
            exit,
        },
    );
    Worker {
        stdout: Box::new(stdout_end),
        stderr: Box::new(stderr_end),
        exit: Box::pin(async move { exited.await.unwrap_or(1) }),
        interrupt: Some(Box::new(move || interrupted.store(true, Ordering::SeqCst))),
    }
}

/// The fake worker of operation `id`.
pub fn take(id: &str) -> Fake {
    try_take(id).expect("the operation started a worker")
}

/// The fake worker started under the ID `id`, or else the one an operation
/// `id` that replaces its workers runs.
pub fn try_take(id: &str) -> Option<Fake> {
    let mut started = STARTED.lock().unwrap();
    let replacement = |worker: &&String| {
        crate::operations::supervision::worker_id(worker)
            .is_ok_and(|(operation, _)| operation == id)
    };
    let worker = match started.contains_key(id) {
        true => id.to_owned(),
        false => started.keys().find(replacement)?.clone(),
    };
    started.remove(&worker)
}

/// The fake worker of the operation that works in the workspace
/// `workspace`.
pub fn take_in(workspace: &SpaceId) -> Fake {
    let mut started = STARTED.lock().unwrap();
    let selector = SpaceSelector::id(workspace);
    let id = (started.iter_mut())
        .find_map(|(id, fake)| {
            let named = fake.order.spec.workspace_mut();
            named
                .is_some_and(|named| *named == selector)
                .then(|| id.clone())
        })
        .expect("an operation in the workspace started a worker");
    started.remove(&id).expect("the worker was just found")
}

impl Fake {
    pub async fn stdout(&mut self, line: &str) {
        self.stdout
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }

    pub async fn stderr(&mut self, line: &str) {
        self.stderr
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }

    /// Exit with `code`, closing its streams.
    pub fn exit(self, code: i32) {
        let _ = self.exit.send(code);
    }
}
