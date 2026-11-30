//! Requests a tracked execution makes about its own run.
use std::time::Duration;

use tokio::{
    io::BufReader,
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::timeout,
};

use crate::connection::{Daemon, Prepared, is_unreachable, open_split, request, stream_closed};
use shoal_protocol::{
    executions::ExecutionKind,
    paths::Paths,
    processes::Identity,
    protocol::{self, Body, ExecutionMethod, Method, Reattach, Request, Response, timing},
    space_names::SpaceSelector,
};

/// Register the execution `execute`, an [`ExecutionMethod::Execute`], and
/// keep its connection for the execution's lifetime: the halves the
/// wrapper reads controls from and writes events to, and the daemon's first
/// reply. `limit` bounds the daemon's silence before each frame of that
/// reply.
pub async fn execute(
    daemon: &impl Daemon,
    execute: ExecutionMethod,
    limit: Duration,
) -> anyhow::Result<(BufReader<OwnedReadHalf>, OwnedWriteHalf, Body)> {
    open_split(daemon, execute, limit).await
}

/// What asking a daemon to take back an execution came to.
pub enum Reattached {
    /// The daemon took it back over this connection.
    Attached(BufReader<OwnedReadHalf>, OwnedWriteHalf),
    /// No daemon took the request.
    Unreachable,
    /// A daemon answered and refused it, for this reason.
    Refused(String),
}

/// Ask the daemon of `paths` to take back the execution `request`
/// describes, after its connection dropped.
pub async fn reattach(paths: &Paths, request: &Reattach) -> Reattached {
    let Ok(stream) = UnixStream::connect(&paths.socket).await else {
        return Reattached::Unreachable;
    };
    let (reader, mut writer) = stream.into_split();
    // The launch scope belongs to the previous daemon; the request carries
    // the execution's own token instead.
    let request = Request {
        protocol: protocol::VERSION,
        id: 1,
        method: Method::Reattach(protocol::Reattachment::Reattach(request.clone())),
        scope: None,
    };
    if protocol::write(&mut writer, &request).await.is_err() {
        return Reattached::Unreachable;
    }
    let mut reader = BufReader::new(reader);
    let reply = timeout(
        timing::REATTACH_RESPONSE_TIMEOUT,
        protocol::read::<Response>(&mut reader),
    )
    .await;
    // Any protocol version may answer; only its verdict matters.
    let body = match reply {
        Ok(Ok(reply)) => reply.body,
        Ok(Err(error)) if !stream_closed(&error) && !is_unreachable(&error) => {
            return Reattached::Refused(format!("{error:#}"));
        }
        Ok(Err(_)) | Err(_) => return Reattached::Unreachable,
    };
    match <()>::try_from(body) {
        Ok(()) => Reattached::Attached(reader, writer),
        Err(error) => Reattached::Refused(format!("{error:#}")),
    }
}

/// Refuse a caller other than a merge execution the user authorized.
pub async fn check_merge(daemon: &impl Daemon) -> anyhow::Result<()> {
    request(daemon, ExecutionMethod::CheckMerge).await
}

/// Refuse a caller other than an unmerge execution the user authorized.
pub async fn check_unmerge(daemon: &impl Daemon) -> anyhow::Result<()> {
    request(daemon, ExecutionMethod::CheckUnmerge).await
}

/// Tell the daemon that `signal` ends the session of the execution whose
/// scope `daemon` carries, once it ended what the command runs elsewhere.
pub async fn report_session_signal(
    daemon: &impl Daemon,
    signal: shoal_protocol::protocol::SessionSignal,
) -> anyhow::Result<()> {
    request(daemon, ExecutionMethod::SessionSignalled { signal }).await
}

/// A command's run in `space`, as a picker that chooses the space judges
/// it. It has no answer to read, since it is never sent: the command's
/// wrapper registers its run over its own connection, with its identity.
pub fn command_run(space: SpaceSelector) -> Prepared<std::convert::Infallible> {
    let wrapper = Identity {
        pid: 0,
        birth: String::new(),
        unique: None,
    };
    Prepared::new(ExecutionMethod::Execute {
        space,
        wrapper,
        kind: ExecutionKind::Command,
        agent: None,
        model: Default::default(),
        mode: None,
        narrowing: Default::default(),
        new_session: false,
        recover: false,
        source: None,
        job: false,
        publish: false,
        reattach: false,
        queue_entry: None,
        demo: None,
        origin: None,
        merge: None,
    })
}
