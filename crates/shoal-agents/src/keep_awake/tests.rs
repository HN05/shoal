use std::sync::atomic::Ordering;

use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::caffeine::CaffeineEnd;
use shoal_protocol::keep_awake::KeepAwake;
use shoal_protocol::space_names::SpaceSelector;
use tokio::task::JoinHandle;

use super::*;
use crate::{stand_in::Fixture, state::AgentState};

/// How long a loop may take for a pass that the test waits for.
const PASS_GUARD: Duration = Duration::from_secs(60);

async fn has_work(fixture: &Fixture) -> bool {
    has(fixture, Work::TurnsAndWatches).await
}

async fn has(fixture: &Fixture, work: Work) -> bool {
    let agents = &fixture.agents;
    let mut following = Following::new(agents);
    following.current(agents).await.unwrap().has(work)
}

async fn report(fixture: &Fixture, id: &SpaceId, state: AgentState) {
    let space = SpaceSelector::id(id);
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, state, None, None))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_working_agent_has_work() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    assert!(!has_work(&fixture).await);
    for (state, work) in [(AgentState::Working, true), (AgentState::Idle, false)] {
        report(&fixture, &workspace.id, state).await;
        assert_eq!(has_work(&fixture).await, work, "{state}");
    }
}

#[tokio::test]
async fn an_idle_agent_has_work_while_it_receives_an_open_prs_activity() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    fixture
        .recorded
        .open_prs
        .lock()
        .unwrap()
        .insert(workspace.id.clone());
    report(&fixture, &workspace.id, AgentState::Idle).await;
    assert!(has_work(&fixture).await);
    // Once the user walked away under `finish`, only a working turn holds.
    assert!(!has(&fixture, Work::Turns).await);
    report(&fixture, &workspace.id, AgentState::Working).await;
    assert!(has(&fixture, Work::Turns).await);
    // An agent waiting for the user cannot take the PR's activity.
    report(&fixture, &workspace.id, AgentState::Waiting).await;
    assert!(!has_work(&fixture).await);
}

#[tokio::test]
async fn the_lid_lock_holds_while_this_machine_would_hand_work_over() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let mut work = Following::new(agents);
    let lid = Wants::LidUntilHandedOver;
    let workspace = fixture.workspace("agent").await;
    report(&fixture, &workspace.id, AgentState::Working).await;
    // A machine in no hub, or the hub's own, keeps its work.
    assert_eq!(
        wanted(agents, daemon, &mut work, lid).await,
        Some(Lock::None)
    );
    fixture.recorded.hands_over.store(true, Ordering::SeqCst);
    assert_eq!(
        wanted(agents, daemon, &mut work, lid).await,
        Some(Lock::Lid)
    );
    report(&fixture, &workspace.id, AgentState::Idle).await;
    assert_eq!(
        wanted(agents, daemon, &mut work, lid).await,
        Some(Lock::None)
    );
}

/// Granted at once, it runs the command it is given until the daemon's
/// input closes.
fn holds(_: Lock) -> &'static [&'static str] {
    &["sh", "-c", "exec \"$@\"", "inhibitor"]
}

/// Granted at once, it ends on its own.
fn ends(_: Lock) -> &'static [&'static str] {
    &["sh", "-c", "echo held", "inhibitor"]
}

/// Run the keep-awake loop over `inhibitor`, with what its passes apply.
fn looping(
    fixture: &Fixture,
    inhibitor: fn(Lock) -> &'static [&'static str],
) -> (JoinHandle<()>, watch::Receiver<Option<Applying>>) {
    let applied = fixture.agents.applied.0.subscribe();
    let agents = fixture.agents.clone();
    let daemon: Arc<dyn Daemon> = fixture.daemon.clone();
    let task = tokio::spawn(async move { follow(&agents, &*daemon, inhibitor).await });
    (task, applied)
}

/// Wait for a pass that applies what `applied` accepts.
async fn pass(
    applied: &mut watch::Receiver<Option<Applying>>,
    mut accepted: impl FnMut(Applying) -> bool,
) -> Applying {
    let waited = applied.wait_for(|applying| applying.is_some_and(&mut accepted));
    let applying = tokio::time::timeout(PASS_GUARD, waited)
        .await
        .expect("no pass applied what the test waits for")
        .unwrap();
    applying.unwrap()
}

#[tokio::test]
async fn a_turn_holds_the_machine_awake_until_it_ends() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'work'\n").await;
    let workspace = fixture.workspace("agent").await;
    let (looping, mut applied) = looping(&fixture, holds);
    report(&fixture, &workspace.id, AgentState::Working).await;
    pass(&mut applied, |applying| applying.lock == Lock::Full).await;
    report(&fixture, &workspace.id, AgentState::Idle).await;
    pass(&mut applied, |applying| applying.lock == Lock::None).await;
    looping.abort();
}

#[tokio::test]
async fn always_holds_the_full_lock_without_agents() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'always'\n").await;
    let (looping, mut applied) = looping(&fixture, holds);
    pass(&mut applied, |applying| applying.lock == Lock::Full).await;
    looping.abort();
}

#[tokio::test]
async fn a_wake_starts_the_lock_that_the_sleep_held_back() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    report(&fixture, &workspace.id, AgentState::Working).await;
    // Unlike the loop's start, its first pass applies the caffeine.
    (fixture.agents)
        .caffeinate(KeepAwake::Work, CaffeineEnd::NextWake)
        .await
        .unwrap();
    fixture.agents.machine_asleep(true);
    let (looping, mut applied) = looping(&fixture, holds);
    let first = pass(&mut applied, |applying| applying.generation.is_some()).await;
    assert_eq!(first.lock, Lock::None);
    fixture.agents.machine_asleep(false);
    pass(&mut applied, |applying| applying.lock == Lock::Full).await;
    looping.abort();
}

#[tokio::test]
async fn a_lost_inhibitor_raises_an_alert_and_waits() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'work'\n").await;
    let workspace = fixture.workspace("agent").await;
    report(&fixture, &workspace.id, AgentState::Working).await;
    let (looping, mut applied) = looping(&fixture, ends);
    let notified = || !fixture.recorded.notified.lock().unwrap().is_empty();
    pass(&mut applied, |applying| {
        applying.lock == Lock::None && notified()
    })
    .await;
    let notified = fixture.recorded.notified.lock().unwrap();
    assert_eq!(notified[0].0, AlertKind::KeepAwakeFailed);
    looping.abort();
}

#[tokio::test]
async fn a_caffeine_answers_once_the_loop_holds_its_level() {
    let fixture = Fixture::with_config("[machine]\nkeep_awake = 'off'\n").await;
    let workspace = fixture.workspace("agent").await;
    report(&fixture, &workspace.id, AgentState::Working).await;
    let (looping, mut applied) = looping(&fixture, holds);
    pass(&mut applied, |_| true).await;
    (fixture.agents)
        .caffeinate(KeepAwake::Work, CaffeineEnd::NextWake)
        .await
        .unwrap();
    let applying = (*applied.borrow()).unwrap();
    assert!(applying.generation.is_some() && applying.lock == Lock::Full);
    looping.abort();
}
