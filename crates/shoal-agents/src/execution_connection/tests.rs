use std::time::Duration;

use shoal_core::test_support::assert_pending;
use shoal_ids::report_ids::ReportId;
use shoal_protocol::profile::Kind;
use tokio::time::advance;

use super::*;
use crate::stand_in::Fixture;

pub(super) fn context(space: &SpaceId, agent: Option<&str>) -> ExecutionContext {
    ExecutionContext {
        worktree: None,
        space: SpaceSelector::id(space),
        wrapper: crate::process::identity::capture(std::process::id())
            .unwrap()
            .unwrap(),
        kind: ExecutionKind::Command,
        agent: agent.map(TrackedAgent::named),
        recover: true,
        reattach: true,
        job: false,
        jobserver: false,
        shoal_run: false,
        cache_claim: None,
        publish: false,
        queue_entry: None,
        demo: None,
        origin: None,
        merge: None,
        caller: Caller::root().clone(),
    }
}

#[tokio::test(start_paused = true)]
async fn each_event_tallies_its_store_steps_without_the_wait_for_the_event() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("work").await.id;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let mut execution = registration::register(agents, daemon, context(&space, None))
        .await
        .unwrap()
        .execution;
    let (socket, _wrapper) = UnixStream::pair().unwrap();
    let controls = Controls::new(socket.into_split().1);
    let (sender, mut incoming) = mpsc::channel(2);
    let mut hold = None;
    let relaying = Relaying {
        agents,
        daemon,
        controls: &controls,
        incoming: &mut incoming,
        hold: &mut hold,
    };
    let mut relay = Box::pin(relay_reporting(relaying, &mut execution));
    assert_pending(&mut relay).await;
    advance(Duration::from_secs(600)).await;

    let (release, held) = std::sync::mpsc::channel();
    let mut busy = Box::pin(agents.store.write(move |_| Ok(held.recv()?)));
    assert_pending(&mut busy).await;
    let stopped = ExecutionEvent::CommandStopped {
        argv: vec!["make".into()],
        report: ReportId::generate(),
    };
    sender.send(Ok(stopped)).await.unwrap();
    assert_pending(&mut relay).await;
    advance(Duration::from_millis(200)).await;
    release.send(()).unwrap();
    busy.await.unwrap();

    let finished = ExecutionEvent::Finished {
        exit_code: 0,
        error: None,
        memory: None,
    };
    sender.send(Ok(finished)).await.unwrap();
    let last = relay.await;
    let _updating = agents.gates.quiesce().await;
    let mut ending = Box::pin(end_connection(
        agents, daemon, execution, controls, last, hold,
    ));
    let connections = agents.executions.connections().await;
    assert_pending(&mut ending).await;
    advance(Duration::from_millis(300)).await;
    drop(connections);
    ending.await.unwrap();

    let units = agents.slow_record.newest_first();
    let [finished, stopped] = units.as_slice() else {
        panic!("{units:?}");
    };
    for unit in &units {
        assert_eq!(unit.kind, UnitKind::Event);
        assert_eq!(unit.space.as_ref(), Some(&space));
    }
    assert_eq!(stopped.subject, "command_stopped");
    assert_eq!(stopped.total_ms, 200.0);
    assert_eq!(finished.subject, "finished");
    assert_eq!(finished.total_ms, 300.0);
    for (unit, source) in [(stopped, "saved_agents.rs"), (finished, "completion.rs")] {
        assert!(
            unit.steps
                .iter()
                .any(|step| step.kind == Kind::StoreRun && step.source.contains(source)),
            "{unit:?}"
        );
    }
}
