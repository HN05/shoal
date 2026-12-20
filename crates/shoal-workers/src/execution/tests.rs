use super::*;
use crate::{
    client::connection::CommandPaths,
    env::{Environment, Launch},
    protocol::{self, Body, ErrorCode, RemoteError, Request, Response},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::connection::ProtocolMismatch;
use tokio::net::UnixListener;

/// What the wrapper a helper test process runs reads of it, built as a
/// wrapper's entry point builds it, under the state in its directory.
pub(super) struct Wrapper {
    paths: CommandPaths,
    env: Environment,
    http: shoal_http::LazyClient,
    launch: Launch,
}

impl Wrapper {
    /// This process's wrapper, in the slot of `queue_entry` when given.
    pub(super) fn here(queue_entry: Option<QueueEntryId>) -> Self {
        let root = std::env::current_dir().unwrap();
        Self::at(&root, queue_entry)
    }

    fn at(root: &std::path::Path, queue_entry: Option<QueueEntryId>) -> Self {
        let launch = Launch::default();
        Self {
            paths: CommandPaths::new(crate::paths::Paths::for_test(root), None),
            env: Environment::default(),
            http: Default::default(),
            launch: match queue_entry {
                Some(entry) => launch.in_slot_of(entry),
                None => launch,
            },
        }
    }

    /// This wrapper, which inherited `env`.
    pub(super) fn inheriting(self, env: Environment) -> Self {
        Self { env, ..self }
    }

    pub(super) fn caller(&self) -> Caller<'_> {
        Caller {
            paths: &self.paths,
            env: &self.env,
            http: &self.http,
            launch: &self.launch,
            json: false,
            place: None,
        }
    }
}

/// What `setup` returns when the daemon answers its first request with
/// `response`.
async fn setup_answered(mut response: Response) -> Result<i32> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let wrapper = Wrapper::at(temp.path(), None);
    let paths = &wrapper.paths;
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let daemon = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request: Request = protocol::read(&mut stream).await.unwrap();
        response.id = request.id;
        protocol::write(&mut stream, &response).await.unwrap();
    });
    let result = setup(wrapper.caller(), "worker".into(), None).await;
    daemon.await?;
    result
}

#[tokio::test]
async fn setup_preserves_inspectable_codes() {
    for code in [
        ErrorCode::ScopeDenied,
        ErrorCode::OperationFailed,
        ErrorCode::ExecutionFailed,
        ErrorCode::ProtocolMismatch,
        ErrorCode::Unknown("future_code".into()),
    ] {
        let response = Response::new(1, Body::error(code.clone(), "failed: detail"));
        let error = setup_answered(response).await.unwrap_err();
        assert!(!error.is::<ProtocolMismatch>());
        let remote = error.downcast_ref::<RemoteError>().unwrap();
        assert_eq!(remote.code, code);
        assert_eq!(remote.message, "failed: detail");
    }
}

#[tokio::test]
async fn setup_reports_a_protocol_mismatch_before_the_error() {
    for code in [
        ErrorCode::ProtocolMismatch,
        ErrorCode::Unknown("future_code".into()),
    ] {
        let mut response = Response::new(1, Body::error(code, "old daemon"));
        response.protocol += 1;
        let error = setup_answered(response).await.unwrap_err();
        assert!(error.is::<ProtocolMismatch>());
        assert!(!error.is::<RemoteError>());
    }
}

mod overload;
pub(super) mod terminal;
