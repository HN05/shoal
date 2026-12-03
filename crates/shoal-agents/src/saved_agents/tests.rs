use crate::execution::recovery::{self, LastSession, LastSessionExt as _, SavedFile, SavedKind};
use crate::follow_ups::FollowUps;
use crate::stand_in::Fixture;
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TrackedAgent;

/// The executions and kinds the store records of `space`, with their agents.
async fn recorded(fixture: &Fixture, space: &SpaceId) -> Vec<(String, SavedKind, Option<String>)> {
    let space = space.clone();
    let files = (fixture.agents.store)
        .read(move |db| crate::saved_agents::rows::of_space(db, &space))
        .await
        .unwrap();
    let described = |file: SavedFile| {
        let agent = file.agent.map(|agent| agent.name().to_owned());
        (file.execution.to_string(), file.kind, agent)
    };
    files.into_iter().map(described).collect()
}

fn save_stopped(fixture: &Fixture, space: &SpaceId, execution: &str) {
    let agent = TrackedAgent::named("claude");
    let execution = ExecutionId::from(execution);
    let paths = &fixture.agents.paths;
    recovery::save_record(paths, space, &execution, &agent, None, None).unwrap();
}

fn save_last_session(fixture: &Fixture, space: &SpaceId, execution: &str) {
    let agent = TrackedAgent::named("codex");
    let execution = ExecutionId::from(execution);
    LastSession::save(&fixture.agents.paths, space, &agent, &execution, None).unwrap();
}

#[tokio::test]
async fn a_space_records_each_agent_its_files_save() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    save_stopped(&fixture, &space, "b");
    save_last_session(&fixture, &space, "a");
    save_stopped(&fixture, &space, "c");

    fixture.agents.record_saved(&space).await;

    let stopped = |id: &str| (id.to_owned(), SavedKind::Stopped, Some("claude".to_owned()));
    let last = (
        "a".to_owned(),
        SavedKind::LastSession,
        Some("codex".to_owned()),
    );
    assert_eq!(
        recorded(&fixture, &space).await,
        [stopped("b"), stopped("c"), last]
    );
}

#[tokio::test]
async fn a_discarded_or_restored_agent_leaves_the_record() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    save_stopped(&fixture, &space, "discarded");
    save_last_session(&fixture, &space, "restored");
    fixture.agents.record_saved(&space).await;
    let paths = &fixture.agents.paths;
    let discarded = recovery::record_path(paths, &space, &ExecutionId::from("discarded"));
    let restored = LastSession::path(paths, &space, &ExecutionId::from("restored"));

    recovery::consume(&discarded).unwrap();
    recovery::consume(&restored).unwrap();
    fixture.agents.record_saved(&space).await;

    assert_eq!(recorded(&fixture, &space).await, []);
}

#[tokio::test]
async fn a_record_written_while_no_daemon_ran_is_recorded_at_startup() {
    let fixture = Fixture::new().await;
    let (first, second) = (
        fixture.workspace("first").await.id,
        fixture.workspace("second").await.id,
    );
    save_stopped(&fixture, &first, "stopped");
    save_last_session(&fixture, &second, "exited");

    fixture.agents.record_all_saved().await.unwrap();

    let first_kinds: Vec<_> = (recorded(&fixture, &first).await.into_iter())
        .map(|(id, kind, _)| (id, kind))
        .collect();
    assert_eq!(first_kinds, [("stopped".to_owned(), SavedKind::Stopped)]);
    let second_kinds: Vec<_> = (recorded(&fixture, &second).await.into_iter())
        .map(|(id, kind, _)| (id, kind))
        .collect();
    assert_eq!(
        second_kinds,
        [("exited".to_owned(), SavedKind::LastSession)]
    );
}

#[tokio::test]
async fn files_of_a_space_the_store_lacks_record_nothing() {
    let fixture = Fixture::new().await;
    let space = SpaceId::from("removed");
    save_stopped(&fixture, &space, "stopped");

    fixture.agents.record_saved(&space).await;

    assert_eq!(recorded(&fixture, &space).await, []);
}

/// A wrapper that saved its agent and died unheard leaves an end the daemon
/// cannot verify, which still records what it saved.
#[tokio::test]
async fn an_unverified_end_records_what_its_wrapper_saved() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("lost").await;
    let (execution, _) = crate::queue::tests::connected_agent(&fixture, &workspace).await;
    save_stopped(&fixture, &workspace.id, execution.as_str());

    let unverified = Some("its processes were not proven ended".to_owned());
    let kind = crate::executions::ExecutionKind::Command;
    let (_, follow_ups) = (fixture.agents)
        .record_execution_completion(&execution, kind, None, unverified)
        .await
        .unwrap();
    // An agent's end wakes what watches agents too.
    let ended = FollowUps::wake(Wake::ExecutionUnknown).and(FollowUps::wake(Wake::Agents));
    assert_eq!(follow_ups, ended);

    let kinds: Vec<_> = (recorded(&fixture, &workspace.id).await.into_iter())
        .map(|(id, kind, _)| (id, kind))
        .collect();
    assert_eq!(kinds, [(execution.to_string(), SavedKind::Stopped)]);
}

/// A refresh waits for one of its space under way, so a read of the files
/// taken earlier never commits after a later one.
#[tokio::test]
async fn a_refresh_waits_for_one_of_its_space_under_way() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    save_stopped(&fixture, &space, "stopped");
    let under_way = fixture.agents.gates.lock_saved(&space).await;
    let refresh = {
        let (agents, space) = (fixture.agents.clone(), space.clone());
        tokio::spawn(async move { agents.record_saved(&space).await })
    };
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(recorded(&fixture, &space).await, []);

    drop(under_way);
    refresh.await.unwrap();
    assert_eq!(recorded(&fixture, &space).await.len(), 1);
}

#[tokio::test]
async fn only_a_change_of_a_spaces_saved_agents_wakes_the_waits_on_agents() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("saved").await.id;
    save_stopped(&fixture, &space, "stopped");
    let files = recovery::saved_files(&fixture.agents.paths, &space).unwrap();
    let replace = || {
        let (space, files) = (space.clone(), files.clone());
        (fixture.agents.store).write(move |db| super::rows::replace(db, &space, &files))
    };

    assert_eq!(replace().await.unwrap(), FollowUps::wake(Wake::Agents));
    assert_eq!(replace().await.unwrap(), FollowUps::default());
}
