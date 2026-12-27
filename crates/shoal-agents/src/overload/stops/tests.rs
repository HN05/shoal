use crate::control::{AgentStop, ProtectionExt, Select};
use crate::executions::{ExecutionKind, StartedExecution};
use crate::model::{Protection, Workspace};
use crate::overload::Pressure;
use crate::stand_in::Fixture;
use crate::state::AgentState;
use crate::time::UnixTime;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::CommandKey;
use shoal_protocol::{executions::TrackedAgent, space_names::SpaceSelector};
use shoal_schedule::stopping::Work;
use shoal_schedule::stopping::{RunningJob, Stop};
use std::{sync::Arc, time::Duration};

/// A demo fixture for load waits for healthy readings before load picks
/// it again, so it cannot keep the agents that load comes from running.
#[tokio::test]
async fn a_restarted_demo_waits_for_recovery_before_load_picks_it_again() {
    let fixture = Arc::new(Fixture::new().await);
    let execution: ExecutionId = "demo".into();
    let demo = Stop {
        space: Some("space".into()),
        work: Work::Demo(execution.clone()),
        band: None,
    };
    assert!(fixture.agents.frees(&*fixture.daemon, &demo));
    fixture
        .agents
        .overload_recovery()
        .demo_restarted(&execution);
    assert!(!fixture.agents.frees(&*fixture.daemon, &demo));
    // Readings of an earlier epoch admit nothing.
    let recovery = &fixture.agents.overload_recovery();
    recovery.publish(Some(recovery.epoch() + 1));
    assert!(!fixture.agents.frees(&*fixture.daemon, &demo));
    recovery.publish(Some(recovery.epoch()));
    assert!(fixture.agents.frees(&*fixture.daemon, &demo));
}

/// Memory pressure stops an asleep agent's running lease where no work is
/// left to stop, one at a time.
#[tokio::test]
async fn memory_pressure_stops_asleep_agents_running_leases_one_at_a_time() {
    use std::sync::atomic::Ordering;
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    fixture.recorded.asleep_leases.store(2, Ordering::SeqCst);
    let stop = |pressure| fixture.agents.stop_for_overload(daemon, pressure);

    assert!(
        stop(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE
        ))
        .await
    );
    assert_eq!(fixture.recorded.asleep_leases.load(Ordering::SeqCst), 1);
    assert!(
        stop(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE
        ))
        .await
    );
    assert!(
        !stop(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE
        ))
        .await
    );
}

/// A running chat in the fixture's repository, with a heavy chat mode
/// `pair`, and the execution of its agent, which runs in `mode`.
async fn chat_agent(fixture: &Fixture, mode: &str) -> StartedExecution {
    let repo = fixture.repository().await;
    fixture.configure_repository(&repo.id, "[modes.pair]\nworktree = false\n");
    fixture.chat_agent("talk", mode, &repo).await.1
}

/// Load stops a heavy chat's agent, as it stops a workspace's.
#[tokio::test]
async fn load_stops_a_heavy_chats_agent() {
    let fixture = Fixture::new().await;
    let execution = chat_agent(&fixture, "pair").await;

    let stopped = (fixture.agents).stop_for_overload(
        &*fixture.daemon,
        Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
    );

    assert!(stopped.await);
    assert!(*execution.stop.borrow());
}

/// Load never stops a light chat's agent, while a lack of disk space stops
/// it with the others, since any agent may be writing.
#[tokio::test]
async fn load_leaves_a_light_chats_agent_running_while_disk_space_stops_it() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let execution = chat_agent(&fixture, "chat").await;

    assert!(
        !fixture
            .agents
            .stop_for_overload(
                daemon,
                Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(!*execution.stop.borrow());
    let protection = Protection {
        cause: shoal_protocol::agent_ends::EndCause::DiskSpace {
            path: "/".into(),
            free_bytes: 0,
            stop_gib: 2,
            resume_gib: 5,
        },
        between_turns: false,
    };
    let stopped = (fixture
        .agents
        .stop_agents_for_disk_space(daemon, &protection))
    .await;
    assert_eq!(stopped.len(), 1);
    assert!(*execution.stop.borrow());
}

/// Track an agent of `mode` in `workspace`, reporting `state`.
async fn agent_in(
    fixture: &Fixture,
    workspace: &Workspace,
    mode: &str,
    state: AgentState,
) -> StartedExecution {
    let daemon = &*fixture.daemon;
    let execution = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let agent = TrackedAgent {
        mode: mode.into(),
        ..TrackedAgent::named("claude")
    };
    let id = &execution.plan.id;
    (fixture.agents)
        .track_agent(
            daemon,
            id,
            &agent,
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    let selected = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .set_agent_state(daemon, &selected, state, Some(id.clone()), None))
    .await
    .unwrap();
    execution
}

/// A coordinator in a workspace, never interacted with, and a child
/// workspace below it.
async fn coordinator_and_child(fixture: &Fixture) -> (Workspace, Workspace) {
    let parent = fixture.workspace("coordinator").await;
    let child = fixture.workspace("child").await;
    fixture.place_below(&child.id, &parent.id).await;
    (parent, child)
}

/// Load stops a child's working agent before its coordinator's, which
/// would go first on its own, being idle.
#[tokio::test]
async fn load_stops_a_coordinator_only_after_the_agents_below_it() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let (parent, child) = coordinator_and_child(&fixture).await;
    let coordinator = agent_in(&fixture, &parent, "worker", AgentState::Idle).await;
    let worker = agent_in(&fixture, &child, "worker", AgentState::Working).await;
    (fixture
        .agents
        .record_interaction(&child.id, UnixTime::now()))
    .await
    .unwrap();

    assert!(
        fixture
            .agents
            .stop_for_overload(
                daemon,
                Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(*worker.stop.borrow());
    assert!(!*coordinator.stop.borrow());
    assert!(
        fixture
            .agents
            .stop_for_overload(
                daemon,
                Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(*coordinator.stop.borrow());
}

/// Load never stops a light agent for its own sake, but stopping the heavy
/// coordinator above it stops it first.
#[tokio::test]
async fn load_stops_a_light_agent_below_the_heavy_one_it_stops() {
    let fixture = Fixture::new().await;
    let (parent, child) = coordinator_and_child(&fixture).await;
    let coordinator = agent_in(&fixture, &parent, "worker", AgentState::Working).await;
    let light = agent_in(&fixture, &child, "chat", AgentState::Working).await;

    let stopped = (fixture.agents.stop_agents_by_turn(
        &*fixture.daemon,
        &Protection::load(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE,
        )),
        Select::One,
        fixture.agents.agent_turns().await.unwrap(),
    ))
    .await;
    let order: Vec<_> = stopped.iter().map(|agent| agent.id.clone()).collect();
    assert_eq!(order, [light.plan.id.clone(), coordinator.plan.id.clone()]);
}

/// An agent recorded below a coordinator whose wrapper has yet to
/// reconnect, as after a daemon restart, keeps the coordinator running.
#[tokio::test]
async fn load_leaves_a_coordinator_running_above_an_agent_it_cannot_reach() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let (parent, child) = coordinator_and_child(&fixture).await;
    let coordinator = agent_in(&fixture, &parent, "worker", AgentState::Idle).await;
    let unreached = (fixture
        .agents
        .begin_agent_execution(daemon, child.id.as_str()))
    .await
    .unwrap();
    // Recorded as the daemon that tracked it left it.
    let id = unreached.plan.id.clone();
    (fixture.agents.store)
        .write(move |db| {
            crate::executions::records::update(db, &id, |record| {
                record.agent = Some("claude".into())
            });
            Ok(())
        })
        .await
        .unwrap();

    assert!(
        !fixture
            .agents
            .stop_for_overload(
                daemon,
                Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    assert!(!*coordinator.stop.borrow());
}

/// Load stops a command holding memory before the heavy chat's agent that
/// runs beside it, and passes over one that holds next to nothing.
#[tokio::test]
async fn load_stops_a_command_holding_memory_before_an_agent() {
    use crate::queue::{
        Serving,
        state::{Measured, MeasuredKind},
    };
    let fixture = Fixture::new().await;
    let execution = chat_agent(&fixture, "pair").await;
    let repo = fixture.repository().await;
    let queue = &fixture.agents.agent_queue;
    let (stops, stopped) = std::sync::mpsc::channel();
    let command = |name: &str, using: u64| {
        let measured = Measured {
            kind: MeasuredKind::Command(CommandKey::Named(name.into())),
            estimate: shoal_daemon_base::jobs::JobCost::counted_at(8 << 30).estimate,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
        };
        let serving = Serving {
            space: "space".into(),
            queued_after: 0,
        };
        let stops = stops.clone();
        let name = name.to_owned();
        let stop = move |_: &str| drop(stops.send(name));
        let admission = queue.request_measured(&repo.id, Some(serving), measured, false, stop);
        admission.admit_now();
        admission.using(using, 0);
        admission
    };
    let _idle = command("idle", 1 << 20);
    let _building = command("building", 4 << 30);
    let stop = |pressure| fixture.agents.stop_for_overload(&*fixture.daemon, pressure);

    assert!(
        stop(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE
        ))
        .await
    );
    assert_eq!(stopped.try_recv().unwrap(), "building");
    assert!(!*execution.stop.borrow());

    assert!(
        stop(Pressure::Memory(
            shoal_protocol::test_support::pressure::IN_USE
        ))
        .await
    );
    assert!(stopped.try_recv().is_err());
    assert!(*execution.stop.borrow());
}

/// A running CI job goes last: load stops a heavy agent first, and the job
/// only once no agent holding memory is left.
#[tokio::test]
async fn load_stops_a_ci_job_only_after_the_agents() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("worker").await;
    let worker = agent_in(&fixture, &workspace, "worker", AgentState::Working).await;
    let job = fixture.workspace("job").await;
    (fixture.recorded.running_jobs.lock().unwrap()).push(RunningJob {
        space: job.id.clone(),
        started: UnixTime::now(),
    });
    let stop = || {
        fixture.agents.stop_for_overload(
            daemon,
            Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
        )
    };

    assert!(stop().await);
    assert!(*worker.stop.borrow());
    assert!(fixture.recorded.job_stops.lock().unwrap().is_empty());
    assert!(stop().await);
    assert_eq!(fixture.recorded.job_stops.lock().unwrap().len(), 1);
}

/// The load walk stops the agent it reached, whichever agent a fresh
/// order would put first, so an agent that left the order meanwhile never
/// lets another agent go ahead of the work between them.
#[tokio::test]
async fn load_stops_the_agent_the_walk_reached() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let first = fixture.workspace("first").await;
    let second = fixture.workspace("second").await;
    let agents = [
        agent_in(&fixture, &first, "worker", AgentState::Working).await,
        agent_in(&fixture, &second, "worker", AgentState::Working).await,
    ];
    let turns = fixture.agents.agent_turns().await.unwrap();
    let order = fixture.agents.stop_order(daemon, &turns).await;
    let in_order: Vec<&Stop> = (order.stops().iter())
        .filter(|stop| stop.agent().is_some())
        .collect();
    // The agent a fresh choice would pass over for the one ahead of it.
    let [ahead, reached] = in_order[..] else {
        panic!("two agents run: {in_order:?}");
    };
    let started = |stop: &Stop| {
        (agents.iter())
            .find(|agent| Some(&agent.plan.id) == stop.agent())
            .unwrap()
    };

    let stopped = fixture
        .agents
        .stop_agent_for_overload(
            daemon,
            Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
            (&order, reached),
            &turns,
        )
        .await;

    assert_eq!(stopped, AgentStop::Stopped);
    assert!(*started(reached).stop.borrow());
    assert!(!*started(ahead).stop.borrow());
}

/// Holdings of one run, one sampled space and one restarted demo.
struct Held;

impl super::Holdings for Held {
    fn run_using(&self, id: &shoal_ids::queue_entry_ids::QueueEntryId) -> Option<u64> {
        match id.as_str() {
            "building" => Some(4 << 30),
            "idle" => Some(1 << 20),
            _ => None,
        }
    }

    fn space_using(&self, space: &shoal_ids::space_ids::SpaceId) -> Option<u64> {
        (space.as_str() == "quiet").then_some(1 << 20)
    }

    fn demo_restarted(&self, execution: &ExecutionId) -> bool {
        execution.as_str() == "restarted"
    }
}

/// Protection frees memory by stopping a job, a command holding memory, or
/// a heavy agent or a demo of a space not known to hold next to nothing.
#[test]
fn a_stop_frees_memory_only_where_its_work_holds_some() {
    let stop = |space: &str, work: Work| Stop {
        space: Some(space.into()),
        work,
        band: None,
    };
    let agent = |light| Work::Agent {
        execution: "agent".into(),
        light,
    };
    let frees = |stop: Stop| super::frees(&stop, &Held);

    assert!(frees(stop("quiet", Work::Job)));
    assert!(frees(stop("space", Work::Run("building".into()))));
    assert!(!frees(stop("space", Work::Run("idle".into()))));
    assert!(!frees(stop("space", Work::Run("ended".into()))));
    assert!(frees(stop("space", agent(false))));
    assert!(!frees(stop("space", agent(true))));
    assert!(!frees(stop("quiet", agent(false))));
    assert!(frees(stop("space", Work::Demo("demo".into()))));
    assert!(!frees(stop("space", Work::Demo("restarted".into()))));
}

/// Past the plan, protection spares a command predicted to end within the
/// machine's margin and stops the other, though the spared one is newer.
#[tokio::test]
async fn an_overrun_spares_a_command_predicted_to_end_within_the_margin() {
    use crate::overload::Pressed;
    use crate::queue::{
        Serving,
        state::{Measured, MeasuredKind},
    };
    use shoal_protocol::runs::{EstimateSource, ExpectedDuration};
    use shoal_schedule::overrun::Margin;
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let queue = &fixture.agents.agent_queue;
    let (stops, stopped) = std::sync::mpsc::channel();
    let command = |name: &str, seconds: Option<u64>| {
        let mut estimate = shoal_daemon_base::jobs::JobCost::counted_at(8 << 30).estimate;
        if let Some(estimate) = estimate.as_mut() {
            estimate.duration = seconds.map(|seconds| ExpectedDuration {
                seconds,
                margin: 0,
                source: EstimateSource::Own,
                errors: EstimateSource::Own,
            });
        }
        let measured = Measured {
            kind: MeasuredKind::Command(CommandKey::Named(name.into())),
            estimate,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
        };
        let serving = Serving {
            space: "space".into(),
            queued_after: 0,
        };
        let stops = stops.clone();
        let name = name.to_owned();
        let stop = move |_: &str| drop(stops.send(name));
        let admission = queue.request_measured(&repo.id, Some(serving), measured, false, stop);
        admission.admit_now();
        admission.using(4 << 30, 0);
        admission
    };
    let _long = command("long", None);
    let _ending = command("ending", Some(30));
    let pressed = Pressed {
        over: 2 << 30,
        left: Margin {
            bytes: 4 << 30,
            lasts: Duration::from_secs(120),
        },
        stalled: false,
    };

    let stopping = fixture.agents.stop_for_overrun(
        &*fixture.daemon,
        Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
        pressed,
    );

    assert!(stopping.await);
    assert_eq!(stopped.try_recv().unwrap(), "long");
}

#[test]
fn stall_past_its_stop_level_rules_out_a_pause_for_memory_in_use() {
    use crate::overload::Pressed;
    let in_use = Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE);
    let stalled = Pressed {
        stalled: true,
        ..Pressed::default()
    };

    assert!(super::pauses(in_use, Pressed::default()));
    assert!(!super::pauses(in_use, stalled));
}
