use crate::state::QueueState;
use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::{migrated_with, seeds};

use super::*;
use crate::capacity;
use crate::queue::concurrency::PerJob;
use crate::queue::limits::Limits;
use crate::queue::state::{Measured, MeasuredKind};
use crate::queue::waits::WaitKind;
use crate::queue::{AgentQueue, OneShotAdmission};
use shoal_daemon_base::run_usage::{Jobs, RecordedJobCost};
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource, Margin};
use std::collections::HashSet;

const GIB: u64 = 1 << 30;

const ADMITTED: By = By::Admission { updated: false };

#[test]
fn a_restore_has_a_turn_due_for_updates_or_once_its_own_wait_ends() {
    let cases = [
        (By::Admission { updated: false }, false, false),
        (By::Admission { updated: true }, false, true),
        (By::Admission { updated: false }, true, true),
        (By::Request { updated: false }, false, false),
        // A caller starts it before what it waits for comes.
        (By::Request { updated: false }, true, false),
        (By::Request { updated: true }, false, true),
    ];
    for (by, automatic, due) in cases {
        assert_eq!(by.turn_due(automatic), due, "{automatic}, due {due}");
    }
}

/// A requested start of a restore that only PR or issue updates wait for
/// records that it has a turn to start.
#[tokio::test]
async fn a_requested_restore_with_only_item_updates_misses_its_turn_until_it_starts() -> Result<()>
{
    use crate::first_turns::{SinceRestore, since_restore};
    use crate::queue::tests::live;
    let fixture = crate::stand_in::Fixture::new().await;
    let ws = fixture.workspace("selected").await;
    let execution = shoal_ids::execution_ids::ExecutionId::from("idle");
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle"}"#;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents
        .seed_saved_json(daemon, &ws.id, &execution, record)
        .await?;
    let space = shoal_protocol::space_names::SpaceSelector::id(&ws.id);
    agents
        .queue_stopped_restore(daemon, &space, &execution, Default::default())
        .await?;
    fixture.recorded.updated.lock().unwrap().push(ws.id.clone());
    let entries = live(&fixture).await;

    let (start, _) = agents.mark_requested_starting(daemon, &entries[0]).await?;
    assert!(start.is_some());

    let since = since_restore(&agents.store.state(), &ws.id);
    assert_eq!(since, SinceRestore::MissedTurn);
    Ok(())
}

/// Record a launch `id` in `state`, whose start carries an environment.
fn launch(db: &Write<'_>, id: &str, state: EntryState) {
    let entry = crate::queue::store::seeds::QueueEntry::new(id, QueueKind::Launch, state);
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
}

/// When marking `id` starting saw it, as its row keeps it.
fn seen_at(db: &Write<'_>, id: &str) -> Option<UnixTime> {
    crate::queue::store::seeds::entry(&db.state(), id, |entry| entry.queued.entry().seen_at)
        .unwrap()
}

#[test]
fn a_waiting_launch_starts_and_records_when() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    launch(&db, "a", EntryState::Queued);
    let now = UnixTime::now();
    let start = mark_entry_starting(&db, "a".into(), now, None, &HashSet::new(), ADMITTED).unwrap();
    assert_eq!(start.map(|start| start.id), Some("a".into()));
    assert_eq!(seen_at(&db, "a"), Some(now));
}

#[test]
fn a_launch_another_pass_started_gives_no_start_and_keeps_its_marks() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    launch(&db, "a", EntryState::Starting);
    let start = mark_entry_starting(
        &db,
        "a".into(),
        UnixTime::now(),
        None,
        &HashSet::new(),
        ADMITTED,
    );
    assert!(start.unwrap().is_none());
    assert_eq!(seen_at(&db, "a"), None);
}

#[test]
fn a_launch_that_left_the_queue_gives_no_start() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let start = mark_entry_starting(
        &db,
        "a".into(),
        UnixTime::now(),
        None,
        &HashSet::new(),
        ADMITTED,
    );
    assert!(start.unwrap().is_none());
}

/// Record a launch `a` waiting in a chat, which a move then takes,
/// returning the chat.
fn launch_in_moving_chat(db: &Write<'_>) -> SpaceId {
    let chat = shoal_protocol::test_support::chat("talk", None, "talk", "/root".as_ref());
    seeds::chat(db, &chat).unwrap();
    let entry = crate::queue::store::seeds::QueueEntry {
        space: Some(chat.id.clone()),
        ..crate::queue::store::seeds::QueueEntry::new("a", QueueKind::Launch, EntryState::Queued)
    };
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
    chat.id
}

fn state(db: &Write<'_>, id: &str) -> QueueState {
    crate::queue::store::seeds::entry(&db.state(), id, |entry| entry.state()).unwrap()
}

#[tokio::test]
async fn an_update_after_selection_keeps_the_restore_queued() -> Result<()> {
    use crate::queue::tests::{limit_globally, live, stopped_agents};
    let fixture = crate::stand_in::Fixture::new().await;
    limit_globally(&fixture, 1);
    let ws = fixture.workspace("selected").await;
    let _agents = stopped_agents(&fixture, &[&ws]).await;
    let entries = live(&fixture).await;
    let [restore] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    fixture
        .set_state(&ws.id, crate::state::WorkspaceState::Updating, None)
        .await;
    let leaving = Leaving {
        entries: HashMap::new(),
        oneshots: Vec::new(),
    };
    fixture
        .agents
        .mark_starting(
            &*fixture.daemon,
            vec![restore.id.clone()],
            leaving,
            UnixTime::now(),
        )
        .await?;
    let entries = live(&fixture).await;
    assert_eq!(entries[0].state, QueueState::Queued, "{entries:?}");
    Ok(())
}

#[test]
fn a_launch_whose_space_a_move_took_since_its_admission_keeps_waiting() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = launch_in_moving_chat(&db);

    let moving = HashSet::from([chat]);
    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), None, &moving, ADMITTED);
    assert!(start.unwrap().is_none());
    assert_eq!(state(&db, "a"), QueueState::Queued);
}

#[test]
fn a_requested_start_of_a_launch_whose_space_a_move_took_is_refused() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = launch_in_moving_chat(&db);

    let moving = HashSet::from([chat.clone()]);
    let Err(refusal) = mark_requested(&db, "a".into(), Some(&chat), &moving, false) else {
        panic!("the start of a moving space's launch went ahead");
    };
    assert_eq!(
        crate::refusal::Reason::of(&refusal),
        Some(crate::refusal::Reason::MoveInProgress)
    );
    assert_eq!(state(&db, "a"), QueueState::Queued);
}

/// A waiting entry `id` that admission weighs as `work`.
fn waiting(id: &str, work: Work) -> Waiting {
    Waiting {
        id: id.into(),
        repository: None,
        work,
        light: false,
        band: Band::Unranked,
    }
}

/// What a launch's record keeps once it starts.
fn launch_waiter() -> Waiter {
    Waiter {
        kind: WaitKind::Launch,
        repository: None,
        space: None,
        run: None,
        queued_at: UnixTime::from_seconds(1),
        light: false,
        pooled: false,
    }
}

#[test]
fn each_entry_a_pass_passed_over_waits_for_what_held_it_its_blockers_or_else_its_wake() {
    let update = Work::Restore {
        holds_slot: false,
        wake: Wake::Update { due: false },
    };
    let launch = Work::Launch { at_once: false };
    let work = WaitingWork {
        entries: vec![
            waiting("held", launch),
            waiting("restore", update),
            waiting("admitted", launch),
            waiting("staggered", launch),
        ],
        blocked: vec!["blocked".into()],
        waiters: HashMap::from([("no carrier".into(), launch_waiter())]),
        kept_out: vec!["held by its caller".into()],
        ..WaitingWork::default()
    };
    let admission = Admission {
        admitted: vec!["admitted".into()],
        held: HashMap::from([
            ("held".into(), HeldBy::MaxHeavyAgents),
            ("moving".into(), HeldBy::Moving),
        ]),
        ..Admission::default()
    };

    let reasons = work.wait_reasons(&admission, true);

    let mut named: Vec<(String, WaitReason)> = (reasons.into_iter())
        .map(|(id, reason)| (id.to_string(), reason))
        .collect();
    named.sort();
    assert_eq!(
        named,
        [
            ("blocked".into(), WaitReason::Blocked),
            ("held".into(), WaitReason::MaxHeavyAgents),
            ("held by its caller".into(), WaitReason::Other),
            ("moving".into(), WaitReason::Moving),
            ("no carrier".into(), WaitReason::Other),
            ("restore".into(), WaitReason::Update),
            ("staggered".into(), WaitReason::Other),
        ]
    );
}

#[test]
fn work_that_awaits_warmings_is_held_out_of_admission() {
    let awaited =
        Vec::from(
            [("node", 110), ("target", 130)].map(|(cache, until)| AwaitedWarming {
                cache: cache.into(),
                until: Some(UnixTime::from_seconds(until)),
            }),
        );
    let job = Work::Job { cost: cost() };
    let mut work = WaitingWork {
        entries: vec![waiting("awaiting", job), waiting("ready", job)],
        awaited_warmings: HashMap::from([("awaiting".into(), awaited)]),
        ..WaitingWork::default()
    };

    hold_back_for_warmings(&mut work);

    let left: Vec<&str> = work.entries.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(left, ["ready"]);
    let held = HeldBy::Warming {
        caches: vec!["node".into(), "target".into()],
        until: Some(UnixTime::from_seconds(130)),
    };
    assert_eq!(work.held_out, [("awaiting".into(), held)]);
}

#[test]
fn a_leaving_entry_records_its_estimate_or_what_its_kind_counts_at_and_a_resume_nothing() {
    let waiter = |kind| Waiter {
        kind,
        repository: None,
        space: None,
        run: None,
        queued_at: UnixTime::from_seconds(1),
        light: false,
        pooled: false,
    };
    let measured = Work::Measured {
        expected: Some(9),
        footprint: Some(crate::capacity::Footprint {
            whole: 9,
            central: 9,
        }),
        runs_for: None,
        after_stop: false,
    };
    let unestimated = Work::Job {
        cost: crate::capacity::JobCost::default(),
    };
    let work = WaitingWork {
        entries: vec![
            waiting("command", measured),
            waiting("launch", Work::Launch { at_once: false }),
            waiting("unestimated", unestimated),
            waiting("resume", measured),
        ],
        waiters: HashMap::from([
            ("command".into(), waiter(WaitKind::Command)),
            ("launch".into(), waiter(WaitKind::Launch)),
            ("unestimated".into(), waiter(WaitKind::Job)),
            ("resume".into(), waiter(WaitKind::Command)),
        ]),
        resumes: HashSet::from(["resume".into()]),
        ..WaitingWork::default()
    };
    let assumed = Assumed {
        build: Some(4),
        agent: Some(3),
    };
    let memory = |id: &str| {
        let wait = work.leaving(&id.into(), Vec::new(), assumed);
        wait.map(|wait| wait.memory)
    };

    assert_eq!(memory("command"), Some(Some(9)));
    assert_eq!(memory("launch"), Some(Some(3)));
    assert_eq!(memory("unestimated"), Some(Some(4)));
    assert_eq!(memory("resume"), None);
}

/// The record of the launch `id`'s wait.
fn launch_wait(id: &str) -> QueueWait {
    QueueWait {
        entry: id.into(),
        kind: WaitKind::Launch,
        repository: None,
        space: None,
        run: None,
        rank: None,
        light: false,
        memory: None,
        queued_at: UnixTime::from_seconds(1),
        holds: Vec::new(),
        pooled: false,
    }
}

/// The entries whose waits `db` recorded.
fn recorded_waits(db: &Write<'_>) -> Vec<String> {
    let recorded = crate::queue::waits::store::waits_since(&db.state(), UnixTime::EPOCH);
    (recorded.into_iter())
        .map(|started| started.wait.entry.to_string())
        .collect()
}

#[test]
fn a_launch_that_starts_records_its_wait_once() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    launch(&db, "a", EntryState::Queued);
    let now = UnixTime::from_seconds(100);

    mark_entry_starting(
        &db,
        "a".into(),
        now,
        Some(launch_wait("a")),
        &HashSet::new(),
        ADMITTED,
    )
    .unwrap();
    // Another pass finds it starting already.
    mark_entry_starting(
        &db,
        "a".into(),
        now,
        Some(launch_wait("a")),
        &HashSet::new(),
        ADMITTED,
    )
    .unwrap();

    assert_eq!(recorded_waits(&db), ["a"]);
}

#[test]
fn a_launch_a_move_keeps_waiting_records_no_wait() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let moving = HashSet::from([launch_in_moving_chat(&db)]);

    let now = UnixTime::from_seconds(100);
    mark_entry_starting(
        &db,
        "a".into(),
        now,
        Some(launch_wait("a")),
        &moving,
        ADMITTED,
    )
    .unwrap();

    assert!(recorded_waits(&db).is_empty());
}

/// The slot of a pooled start's claim, won for `granted`.
fn claim_slot(granted: Option<&str>) -> Slot {
    Slot {
        repository: None,
        activity: crate::capacity::Activity::Pooled,
        granted: granted.map(|space| space.to_owned().into()),
    }
}

#[test]
fn a_won_start_ranks_with_its_spaces_launch_once_recorded() {
    let urgent = Band::Ranked {
        priority: shoal_protocol::priority::Priority::URGENT,
        tier: shoal_protocol::rank::Tier::New,
    };
    let launch = ("launch".into(), urgent);
    let work = WaitingWork {
        spaced: HashMap::from([("recorded".to_owned().into(), launch)]),
        ..WaitingWork::default()
    };
    let slots = [
        claim_slot(Some("recorded")),
        claim_slot(Some("claimed")),
        claim_slot(None),
    ];
    assert_eq!(
        work.won(&slots, &[]),
        [
            won_start("pooled-recorded", urgent),
            won_start("pooled-claimed", Band::Unranked),
        ]
    );
}

#[test]
fn a_won_start_whose_launch_admission_may_start_goes_by_that_launch() {
    let urgent = Band::Ranked {
        priority: shoal_protocol::priority::Priority::URGENT,
        tier: shoal_protocol::rank::Tier::New,
    };
    let launch = waiting("launch", Work::Launch { at_once: true });
    let work = WaitingWork {
        entries: vec![launch.clone()],
        spaced: HashMap::from([("recorded".to_owned().into(), (launch.id, urgent))]),
        ..WaitingWork::default()
    };
    assert_eq!(
        work.won(&[claim_slot(Some("recorded"))], &[]),
        [won_start("launch", urgent)]
    );
}

fn won_start(id: &str, band: Band) -> Won {
    Won {
        id: id.into(),
        band,
        job: None,
    }
}

#[test]
fn a_won_job_goes_by_its_queued_entry_and_a_bid_wins_nothing() {
    let urgent = Band::Ranked {
        priority: shoal_protocol::priority::Priority::URGENT,
        tier: shoal_protocol::rank::Tier::New,
    };
    let job = waiting("job", Work::Job { cost: cost() });
    let work = WaitingWork {
        entries: vec![job.clone()],
        spaced: HashMap::from([("won".to_owned().into(), (job.id, urgent))]),
        ..WaitingWork::default()
    };
    let held = [
        HeldJob {
            space: "won".to_owned().into(),
            cost: cost(),
            won: true,
        },
        HeldJob {
            space: "bid".to_owned().into(),
            cost: cost(),
            won: false,
        },
    ];
    assert_eq!(
        work.won(&[], &held),
        [Won {
            job: Some(cost()),
            ..won_start("job", urgent)
        }]
    );
}

/// Between the grant and its entry, nothing ranks the job, whose bid held
/// its room from every entry.
#[test]
fn a_job_just_granted_keeps_its_room_until_its_entry_is_queued() {
    let held = [HeldJob {
        space: "won".to_owned().into(),
        cost: capacity::JobCost::counted_at(GIB + GIB / 2),
        won: true,
    }];
    let room = |memory| capacity::Room::Free {
        memory,
        deficit: 0,
        unestimated: 2 * GIB,
    };
    let limits = Limits {
        won: WaitingWork::default().won(&[], &held),
        budget: Some(capacity::Budget {
            free: 2 * GIB,
            deficit: 0,
            unestimated: 2 * GIB,
            builds_only: 0,
        }),
        ..Limits::new(capacity::AgentRoom::Open, room(6 * GIB))
    };
    let job = Waiting {
        band: Band::Ranked {
            priority: shoal_protocol::priority::Priority::LOW,
            tier: shoal_protocol::rank::Tier::New,
        },
        ..waiting("low", Work::Job { cost: cost() })
    };

    let pass = admit(&[], &[job], &limits, false);

    assert!(pass.admitted.is_empty(), "{:?}", pass.admitted);
}

fn cost() -> crate::capacity::JobCost {
    crate::capacity::JobCost::counted_at(1 << 30)
}

#[test]
fn a_won_job_that_awaits_a_warming_claims_no_room() {
    let awaited = AwaitedWarming {
        cache: "target".into(),
        until: None,
    };
    let job = waiting("job", Work::Job { cost: cost() });
    let mut work = WaitingWork {
        entries: vec![job.clone()],
        spaced: HashMap::from([("won".to_owned().into(), (job.id, Band::Unranked))]),
        awaited_warmings: HashMap::from([("job".into(), vec![awaited])]),
        ..WaitingWork::default()
    };
    let held = [HeldJob {
        space: "won".to_owned().into(),
        cost: cost(),
        won: true,
    }];

    hold_back_for_warmings(&mut work);

    assert_eq!(work.won(&[], &held), []);
}

#[test]
fn a_won_job_claims_the_cost_its_entry_starts_by() {
    let estimated = crate::capacity::JobCost::counted_at(8 << 30);
    let job = waiting("job", Work::Job { cost: estimated });
    let work = WaitingWork {
        entries: vec![job.clone()],
        spaced: HashMap::from([("won".to_owned().into(), (job.id, Band::Unranked))]),
        ..WaitingWork::default()
    };
    let held = [HeldJob {
        space: "won".to_owned().into(),
        cost: cost(),
        won: true,
    }];
    assert_eq!(work.won(&[], &held)[0].job, Some(estimated));
    // Before its entry waits, the claim's cost stands.
    let unqueued = WaitingWork::default();
    assert_eq!(unqueued.won(&[], &held)[0].job, Some(cost()));
}

#[tokio::test]
async fn a_displaced_command_names_the_work_that_took_its_memory_and_its_space() {
    let fixture = crate::stand_in::Fixture::new().await;
    let workspace = fixture.workspace("api").await;
    let takers = HashMap::from([
        (
            QueueEntryId::from("job"),
            Taker {
                work: shoal_protocol::runs::DisplacingWork::CiJob,
                space: Some(workspace.id.clone()),
            },
        ),
        (
            QueueEntryId::from("gone"),
            Taker {
                work: shoal_protocol::runs::DisplacingWork::Agent,
                space: Some("removed".into()),
            },
        ),
    ]);
    let stopped = |id: &str, by: Option<&str>| StoppedRun {
        id: id.into(),
        by: by.map(QueueEntryId::from),
    };
    let stops = [
        stopped("build", Some("job")),
        stopped("test", Some("gone")),
        stopped("lint", None),
    ];
    let displacements = fixture.agents.displacements(&takers, &stops);
    let by = |stop: &CommandStop| match stop {
        CommandStop::Displaced { by } => by.as_ref().map(|by| {
            (
                by.work,
                by.space.as_ref().map(|space| space.name.to_string()),
            )
        }),
        other => panic!("{other:?}"),
    };
    let named: Vec<_> = (displacements.iter())
        .map(|(id, stop)| (id.to_string(), by(stop)))
        .collect();
    assert_eq!(
        named,
        [
            (
                "build".to_owned(),
                Some((
                    shoal_protocol::runs::DisplacingWork::CiJob,
                    Some("api".to_owned())
                ))
            ),
            (
                "test".to_owned(),
                Some((shoal_protocol::runs::DisplacingWork::Agent, None))
            ),
            ("lint".to_owned(), None),
        ]
    );
}

/// A build whose jobs cost a GiB each, holding its one token.
fn controlled() -> Controlled {
    use super::super::concurrency::PerJob;
    Controlled {
        per_job: PerJob::flat(1 << 30, 0, 0),
        jobserver: true,
        granted: 1,
        reported: shoal_protocol::runs::Tokens {
            granted: 1,
            circulating: 1,
            idle: 0,
        },
        at_start: 0,
        young_jobs: 0,
        using: 2 << 30,
        ends_in: None,
    }
}

#[test]
fn a_ci_job_ranked_above_a_command_takes_a_job_s_room_first() {
    let (command, job) = (Build::Run("command".into()), Build::Job("job".into()));
    let builds = vec![(command.clone(), controlled()), (job.clone(), controlled())];
    let ranked = [job.clone(), command];
    let jobs = JobsOfBuilds {
        token_cap: 15,
        ..JobsOfBuilds::new(
            in_rank_order(builds, &ranked),
            (super::super::concurrency::Memory::Healthy, Vec::new()),
        )
    };
    let room = super::super::concurrency::Room {
        free: Some((1 << 30) + 1),
        overcommitted: 0,
        booking: None,
        booked_band: None,
        behind_unestimated: false,
    };
    assert_eq!(jobs.grants(room, &[]).tokens, [(job, 2)]);
}

#[tokio::test]
async fn manual_sleep_after_selection_holds_both_automatic_and_explicit_restores() -> Result<()> {
    use crate::queue::tests::{live, stopped_agents};
    use shoal_protocol::space_names::SpaceSelector;
    let fixture = crate::stand_in::Fixture::new().await;
    let ws = fixture.workspace("selected").await;
    let _agents = stopped_agents(&fixture, &[&ws]).await;
    let entries = live(&fixture).await;
    let restore = &entries[0];
    let space = SpaceSelector::id(&ws.id);
    fixture
        .agents
        .sleep(
            &*fixture.daemon,
            &space,
            Some(crate::state::Sleep::Manual),
            None,
        )
        .await?;
    let leaving = Leaving {
        entries: HashMap::new(),
        oneshots: Vec::new(),
    };
    fixture
        .agents
        .mark_starting(
            &*fixture.daemon,
            vec![restore.id.clone()],
            leaving,
            UnixTime::now(),
        )
        .await?;
    assert!(
        fixture
            .agents
            .mark_requested_starting(&*fixture.daemon, restore)
            .await
            .is_err()
    );
    let entries = live(&fixture).await;
    assert_eq!(entries[0].state, QueueState::Queued, "{entries:?}");
    Ok(())
}

fn row(id: &str, kind: QueueKind, workspace: &str) -> QueuedRow {
    QueuedRow {
        id: id.to_owned().into(),
        repository: None,
        kind,
        execution: None,
        workspace: Some(SpaceId::from(workspace.to_owned())),
        started_here: true,
        automatic: false,
        job: None,
        mode: None,
        agent: "claude".into(),
        model: None,
        moving: false,
        blocked: false,
        at_once: false,
        queued_at: UnixTime::from_seconds(0),
    }
}

/// A space handed over here waits with its restore, whose band its won
/// claim ranks by, so admission makes room for it.
#[test]
fn a_won_hand_over_ranks_with_its_spaces_restore() {
    let urgent = Band::Ranked {
        priority: shoal_protocol::priority::Priority::URGENT,
        tier: shoal_protocol::rank::Tier::Started,
    };
    let restore = row("restore", QueueKind::Restore, "handed");
    let spaced = entry_spaces(&[restore]);
    let restore = Waiting {
        band: urgent,
        ..waiting(
            "restore",
            Work::Restore {
                holds_slot: false,
                wake: Wake::Recovery { keeps_slot: false },
            },
        )
    };
    let work = WaitingWork {
        spaced: waiting_in_spaces(spaced, std::slice::from_ref(&restore)),
        ..WaitingWork::default()
    };
    let won = work.won(&[claim_slot(Some("handed"))], &[]);
    assert_eq!(won, [won_start("pooled-handed", urgent)]);
}

/// A command estimated at 3.6 GiB with a 1.2 GiB margin, whose repository's
/// runs recorded 21 GiB at one job.
fn command_beside_a_costly_repository_job(queue: &AgentQueue) -> OneShotAdmission<'_> {
    let estimate = Estimate {
        memory: 4 * GIB + 4 * GIB / 5,
        source: EstimateSource::Own,
        margin: Some(Margin {
            memory: GIB + GIB / 5,
            errors: EstimateSource::Own,
        }),
        duration: None,
    };
    let jobs = Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: 21 * GIB,
            source: EstimateSource::Repository,
        }),
        reads_fifo: Some(true),
        model: None,
        prediction: None,
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("check".into())),
        estimate: Some(estimate),
        per_job: Some(PerJob::of(&estimate, jobs, 16)),
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    queue.request_measured(&"repo".into(), None, measured, false, |_| {})
}

#[test]
fn a_command_whose_estimate_fits_starts_whatever_job_cost_its_repository_recorded() {
    let queue = AgentQueue::default();
    let _admission = command_beside_a_costly_repository_job(&queue);
    let [oneshot] = queue.waiting_oneshots().try_into().ok().unwrap();
    let room = capacity::Room::Free {
        memory: 9 * GIB + GIB / 10,
        deficit: 0,
        unestimated: 2 * GIB,
    };
    let limits = Limits::new(capacity::AgentRoom::Open, room);

    let entry = waiting("check", oneshot_work(&oneshot));
    let pass = admit(&[], &[entry], &limits, false);

    assert_eq!(pass.admitted, ["check"], "{:?}", pass.held);
}
