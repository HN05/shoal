use crate::connection::{self, Connector};
use crate::operations::{Followed, Following};
use crate::test_daemon::{Connect as _, start_workspace};
use shoal_core::test_support::stalls::guard;
use shoal_daemon::test_daemon::{TestDaemon, fake};
use shoal_protocol::protocol::{
    ErrorCode, OperationMethod, RemoteError,
    operations::{Ended, Failure, OperationRef, OperationSpec, StartedWorkspace, WorkspaceStart},
};
use shoal_protocol::space_names::SpaceSelector;

async fn follow(app: &Connector, id: &str) -> Ended {
    let mut following = Following::open(app, OperationRef::here(id.into()), 0)
        .await
        .unwrap();
    guard("the operation's end", async {
        loop {
            if let Followed::Ended(ended) = following.next().await.unwrap() {
                return ended;
            }
        }
    })
    .await
}

#[tokio::test]
async fn a_created_workspace_is_prepared_in_an_operation_the_app_follows() {
    let daemon = TestDaemon::start().await;
    let app = daemon.connector();
    let create = start_workspace(&daemon, WorkspaceStart::Name("api".into()));
    let started: StartedWorkspace = connection::request(&app, create).await.unwrap();
    assert_eq!(started.workspace.name, "api");
    assert!(!started.reused);
    let worker = fake::take(started.operation.as_deref().unwrap());
    let OperationSpec::Prepare {
        workspace, steps, ..
    } = worker.order.spec.clone()
    else {
        panic!("expected a preparation: {:?}", worker.order);
    };
    assert_eq!(workspace, SpaceSelector::id(&started.workspace.id));
    assert!(steps.post_setup && steps.pr.is_none() && steps.agent.is_none());
    let failure = Failure::SetupFailed {
        message: "setup command exited with status 2".into(),
    };
    (daemon.fail_preparation(started.operation.as_deref().unwrap(), failure)).await;
    worker.exit(0);
    let Ended::Failed(failure) = follow(&app, started.operation.as_deref().unwrap()).await else {
        panic!("expected the failure");
    };
    assert_eq!(failure.code(), ErrorCode::SetupFailed);
}

#[tokio::test]
async fn following_ends_once_the_followers_scope_token_is_revoked() {
    let daemon = TestDaemon::start().await;
    let own = daemon.workspace("own").await;
    let merge = OperationMethod::StartOperation {
        spec: OperationSpec::Merge {
            workspace: SpaceSelector::id(&own.id),
            options: Default::default(),
        },
        env: None,
    };
    let started: shoal_protocol::protocol::operations::Started =
        connection::request(&daemon.connector(), merge)
            .await
            .unwrap();
    let mut worker = fake::take(&started.id);
    let token = daemon.scope_token(&own).await;
    let agent = daemon.connector().scope(token.clone());
    let mut following = Following::open(&agent, OperationRef::here(started.id.clone()), 0)
        .await
        .unwrap();
    worker.stdout("one").await;
    let first = following.next().await.unwrap();
    assert!(matches!(first, Followed::Event(_)), "{first:?}");
    daemon
        .manager
        .spaces
        .revoke_scope(&SpaceSelector::id(&own.id), token)
        .await
        .unwrap();
    worker.stdout("two").await;
    let error = following.next().await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<RemoteError>().unwrap().code,
        ErrorCode::ScopeDenied
    );
    worker.exit(0);
}
