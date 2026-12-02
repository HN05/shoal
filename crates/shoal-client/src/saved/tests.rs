use super::*;
use crate::test_daemon::Connect as _;
use shoal_core::execution::recovery;
use shoal_daemon::test_daemon::TestDaemon;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::TrackedAgent;

/// A restore consumes a record in its own process; the record it asks for
/// then leaves the agent out, though a refresh meanwhile recorded it again.
#[tokio::test]
async fn a_record_after_a_consumed_restore_leaves_its_agent_out() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("restored").await;
    let (paths, space) = (&daemon.manager.paths, SpaceSelector::id(&workspace.id));
    let agent = TrackedAgent::named("claude");
    let execution = ExecutionId::from("stopped");
    let path = recovery::save_record(paths, &workspace.id, &execution, &agent, None, None);
    let path = path.unwrap();
    daemon.manager.agents.record_saved(&workspace.id).await;
    recovery::consume(&path).unwrap();

    record(space.clone())
        .send(&daemon.connector())
        .await
        .unwrap();

    let saved = read(&daemon.connector(), space).await.unwrap();
    assert!(saved.agents.is_empty(), "{saved:?}");
}
