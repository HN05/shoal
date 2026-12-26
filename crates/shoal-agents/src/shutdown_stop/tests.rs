use crate::execution::recovery::{self, Saved, SavedSession};
use crate::executions::ExecutionKind;
use crate::model::Space;
use crate::shutdown_stop::*;
use crate::stand_in::Fixture;
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// A space's saved work: stopped agents of `agents` and last sessions of
/// `sessions`.
fn saved(agents: &[&str], sessions: &[&str]) -> Saved {
    let session = |id: &&str| SavedSession {
        id: (*id).into(),
        agent: Some("claude".into()),
        stopped_at: None,
        cause: None,
        idle: false,
        waits_in_wrapper: false,
        origin: None,
    };
    Saved {
        agents: agents.iter().map(session).collect(),
        sessions: sessions.iter().map(session).collect(),
        commands: Vec::new(),
    }
}

fn workspace(root: &std::path::Path, name: &str, done: bool) -> Space {
    let mut workspace = crate::model::Workspace::new_record(
        "repo".into(),
        name.into(),
        root.join(name),
        crate::model::Head::Branch(name.into()),
        crate::state::WorkspaceState::Ready,
    );
    if done {
        shoal_protocol::test_support::finish(&mut workspace);
    }
    workspace.number = if done { 7 } else { 3 }.into();
    Space::from(workspace)
}

#[test]
fn only_requested_or_queued_restores_continue_without_the_user() {
    let none = HashSet::new();
    assert!(!waits_for_resume(&saved(&[], &[]), &none, &none));
    let requested = HashSet::from([ExecutionId::from("requested")]);
    assert!(!waits_for_resume(
        &saved(&["requested"], &[]),
        &requested,
        &none
    ));
    // A done workspace's request waits for `shoal resume` to name it, so
    // its caller reads none.
    assert!(waits_for_resume(&saved(&["requested"], &[]), &none, &none));
    let both = saved(&["requested", "unattended"], &[]);
    assert!(waits_for_resume(&both, &requested, &none));
    let queued = HashSet::from([ExecutionId::from("unattended")]);
    assert!(!waits_for_resume(&both, &requested, &queued));
    // A last session, as `shoal daemon stop` keeps a stopped agent, waits.
    assert!(waits_for_resume(&saved(&[], &["kept"]), &none, &none));
}

#[test]
fn the_notification_names_where_each_space_went_and_continues_only_those_left() {
    use super::{handovers, staying};
    use shoal_protocol::hub::{
        packages::{Destination, Handed},
        placement::Decision,
    };
    use shoal_protocol::placement::{Policy, Reason};

    let root = tempfile::tempdir_in("/tmp").unwrap();
    let (gone, left) = (
        workspace(root.path(), "gone", false),
        workspace(root.path(), "left", false),
    );
    let decision = Decision {
        machine: "desk-id".into(),
        name: "desk".into(),
        reason: Reason::NoHeavyAgents,
        policy: Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
    };
    let (unsure, kept) = (
        workspace(root.path(), "unsure", false),
        workspace(root.path(), "kept", false),
    );
    let handed = [
        (
            gone.clone(),
            Handed::Went(Destination::Machine(decision.clone())),
        ),
        (
            unsure.clone(),
            Handed::Unconfirmed(Destination::Machine(decision)),
        ),
        (kept.clone(), Handed::Went(Destination::Hub)),
        (left.clone(), Handed::Stayed("the hub is offline".into())),
    ];
    let told = handovers(&handed);
    let [went, maybe, on_hub, stayed] = told.split("; ").collect::<Vec<_>>()[..] else {
        panic!("{told}");
    };
    assert!(went.starts_with("gone") && went.contains("desk"), "{told}");
    assert!(
        on_hub.starts_with("kept") && on_hub.contains("the hub"),
        "{told}"
    );
    assert!(
        maybe.starts_with("unsure") && maybe.contains("desk"),
        "{told}"
    );
    assert!(
        stayed.starts_with("left") && stayed.contains("the hub is offline"),
        "{told}"
    );
    // A space this machine left to the hub keeps no restore here, confirmed
    // or not, so only the one that stays continues here.
    let here = staying(&[gone, unsure, kept, left.clone()], &handed);
    let here: Vec<_> = here.iter().map(|space| &space.id).collect();
    assert_eq!(here, [&left.id]);
}

#[test]
fn done_workspaces_are_named_since_resume_all_skips_them() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let (open, done) = (
        workspace(root.path(), "open", false),
        workspace(root.path(), "finished", true),
    );
    let commands = |waiting: &[&Space]| resume_commands(waiting).unwrap();
    let (open_only, done_only) = (commands(&[&open]), commands(&[&done]));
    assert!(
        open_only.contains("--all") && !open_only.contains("resume s7"),
        "{open_only}"
    );
    assert!(
        done_only.contains("resume s7") && !done_only.contains("--all"),
        "{done_only}"
    );
    assert_eq!(resume_commands(&[]), None);
    let both = commands(&[&open, &done]);
    assert!(
        both.contains("--all") && both.contains("resume s7"),
        "{both}"
    );
}

#[tokio::test]
async fn a_shutdown_keeps_a_protection_stopped_agent_from_resuming() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("worker").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            &id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    assert!(
        fixture
            .agents
            .stop_for_overload(
                &*fixture.daemon,
                crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE)
            )
            .await
    );
    fixture
        .agents
        .queue_agent_restore(&*fixture.daemon, &id)
        .await
        .unwrap();
    // Its waiting wrapper restores it, not the queue, and ends with the system.
    let restores = fixture.agents.queued_stopped_restores().await.unwrap();
    assert!(!restores.contains(&id), "{restores:?}");

    let mut stop = execution.stop.clone();
    assert!(*stop.borrow_and_update());
    fixture.agents.suspend_queue(true).await;
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .is_err()
    );
    assert!(*stop.borrow());
    fixture.agents.suspend_queue(false).await;
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    assert!(!*stop.borrow_and_update());
}

/// A fixture whose stop saved two agents the read before it missed: one
/// that started after the read and reported no turn, and one that was
/// idle. Returns the space of the first.
async fn stop_saved_one_mid_turn() -> (Fixture, crate::model::Workspace) {
    let fixture = Fixture::new().await;
    let (started, idle) = (
        fixture.workspace("started").await,
        fixture.workspace("idle").await,
    );
    let saved = [
        (&started, "started", None),
        (&idle, "idle", Some(crate::state::AgentState::Idle)),
    ];
    for (space, execution, turn) in saved {
        let execution = ExecutionId::from(execution);
        let agent = shoal_protocol::executions::TrackedAgent::named("claude");
        let record = recovery::Record {
            turn,
            ..recovery::RecordExt::new(&agent, None, recovery::Stage::Stopping, None)
        };
        (fixture
            .agents
            .seed_saved_record(&*fixture.daemon, &space.id, &execution, record, None))
        .await
        .unwrap();
        (fixture
            .agents
            .seed_restore_request(&*fixture.daemon, &execution, Default::default()))
        .await
        .unwrap();
    }
    (fixture, started)
}

#[tokio::test]
async fn a_shutdown_names_work_its_stop_saved_mid_turn_that_the_snapshot_missed() {
    let (fixture, started) = stop_saved_one_mid_turn().await;
    let missed = Leave::ShutDown {
        busy: HashSet::new(),
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    (fixture.agents.leave(&*fixture.daemon, deadline, missed)).await;
    let shutdowns = fixture.recorded.shutdowns.lock().unwrap();
    assert_eq!(shutdowns[0], [started.id.clone()].into());
}

#[tokio::test]
async fn a_hand_over_takes_work_its_stop_saved_mid_turn_that_the_read_missed() {
    let (fixture, started) = stop_saved_one_mid_turn().await;
    let missed = Leave::HandOver(Handing(HashSet::new()), Leaving::Paused);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    (fixture.agents.leave(&*fixture.daemon, deadline, missed)).await;
    let handings = fixture.recorded.handings.lock().unwrap();
    assert_eq!(*handings, [Handing([started.id.clone()].into())]);
}

#[test]
fn walking_away_hands_the_busy_spaces_over_and_a_shutdown_names_them() {
    let id = |id: &str| SpaceId::from(id.to_owned());
    let busy = HashSet::from([id("fix"), id("went")]);
    let Leave::HandOver(handing, Leaving::Away) = leave_plan(Shutdown::Away, busy.clone()) else {
        panic!("walking away hands spaces over as away");
    };
    assert_eq!(handing.0, busy);
    let Leave::ShutDown { busy: named } = leave_plan(Shutdown::System, busy.clone()) else {
        panic!("a system shutdown hands nothing over");
    };
    assert_eq!(named, busy);
}

/// Two spaces, each with an agent running.
struct Running {
    fixture: Fixture,
    spaces: [Space; 2],
    executions: Vec<crate::executions::StartedExecution>,
}

async fn two_running() -> Running {
    let fixture = Fixture::new().await;
    let spaces = [
        fixture.workspace("one").await,
        fixture.workspace("two").await,
    ];
    let mut executions = Vec::new();
    for space in &spaces {
        let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
        let kind = ExecutionKind::Command;
        let begun = agents.begin_execution(daemon, space.id.as_str(), None, kind, Caller::root());
        let execution = begun.await.unwrap();
        agents
            .track_agent(
                daemon,
                &execution.plan.id,
                &shoal_protocol::executions::TrackedAgent::named("claude"),
                &space.id,
                &space.name,
                true,
                Duration::ZERO,
            )
            .await;
        executions.push(execution);
    }
    Running {
        fixture,
        spaces: spaces.map(Space::from),
        executions,
    }
}

impl Running {
    /// The spaces the news of a stop before `shutdown` counts as running
    /// agents, once the stop left none and `handed` went.
    async fn told(&self, shutdown: Shutdown, handed: &[(Space, Handed)]) -> HashSet<SpaceId> {
        let (agents, daemon) = (&self.fixture.agents, &*self.fixture.daemon);
        let stopping = Stopping {
            shutdown,
            alerting: agents.alerting().await,
            stopped: &self.spaces,
        };
        for execution in &self.executions {
            agents.detach_execution(daemon, &execution.plan.id).await;
        }
        assert!(agents.running_agent_workspaces().await.is_empty());
        agents.tell_stop(daemon, &stopping, handed).await;
        let told = std::mem::take(&mut *self.fixture.recorded.running_told.lock().unwrap());
        let [(kind, spaces)] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!(*kind, shutdown.notification());
        spaces.iter().cloned().collect()
    }
}

#[tokio::test]
async fn a_shutdowns_news_reaches_the_agents_it_stopped() {
    let running = two_running().await;
    let told = running.told(Shutdown::System, &[]).await;
    assert_eq!(told, running.spaces.map(|space| space.id).into());
}

#[tokio::test]
async fn a_shutdown_reads_which_agents_run_before_it_stops_them() {
    let Running {
        fixture,
        spaces,
        executions,
    } = two_running().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let ending = async {
        for mut execution in executions {
            execution.stop.changed().await.unwrap();
            let (id, kind) = (execution.plan.id, ExecutionKind::Command);
            let finished = agents.finish_execution(daemon, id, kind, Some(0));
            finished.await.unwrap();
        }
    };
    let stopping = agents.stop_for_system_shutdown(daemon, Duration::from_secs(60));
    guard("the stop", async { tokio::join!(stopping, ending) }).await;
    let told = fixture.recorded.running_told.lock().unwrap().clone();
    let news = (told.into_iter()).find(|(kind, _)| *kind == AlertKind::SystemShutdown);
    let told: HashSet<SpaceId> = news.expect("the stop is news").1.into_iter().collect();
    assert_eq!(told, spaces.map(|space| space.id).into());
}

#[tokio::test]
async fn a_hand_overs_news_leaves_out_the_agents_whose_spaces_went() {
    let running = two_running().await;
    let [gone, stays] = &running.spaces;
    let handed = [
        (gone.clone(), Handed::Went(Destination::Hub)),
        (stays.clone(), Handed::Stayed("the hub is offline".into())),
    ];
    let told = running.told(Shutdown::Away, &handed).await;
    assert_eq!(told, [stays.id.clone()].into());
}

#[test]
fn a_stop_waits_for_ended_commands_within_its_window() {
    let started = tokio::time::Instant::now();
    let after = |window: HandoverWindow| window.keeping_deadline(started) - started;
    // logind's default window leaves the hand-over 4 seconds.
    assert_eq!(
        after(HandoverWindow::Shared(Duration::from_secs(5))),
        Duration::from_secs(2)
    );
    let until = HandoverWindow::Until(started + Duration::from_secs(60));
    assert_eq!(after(until), KEEPING_LIMIT);
    // A window that begins once the stop ended leaves it the whole wait.
    let own = HandoverWindow::Own(Duration::from_secs(1));
    assert_eq!(after(own), KEEPING_LIMIT);
}
