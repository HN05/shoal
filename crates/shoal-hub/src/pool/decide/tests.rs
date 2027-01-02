use shoal_protocol::model::RunnerLabels;
use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    hub::{
        Member,
        directory::{Claimed, Directory, Listed},
        pool::{Grant, PoolEntry, PooledWork},
    },
    launches::SpaceChoice,
    placement::snapshot::{Capacity, Machine, Registered},
    priority::Priority,
    test_support::pooled_task,
};

use super::{
    AfterBid, Arrival, Followed, Heard, RecordJob, Settle, SettleHandover, SettleJob, Standing,
    admits, after_bid, followed, following_machine, forgotten_without_hub, offers, record_job,
    records_win, replayed_by, runs_following, settle, settle_handover, settle_job, standing,
    started_now, starting_machine,
};
use crate::{
    daemon::{ClaimedJob, PooledStart},
    pool::{
        claims::{Claimed as Claim, Step, Work},
        jobs::labels::Labels,
    },
    time::UnixTime,
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

#[test]
fn a_claim_whose_launch_waits_in_the_queue_stays() {
    for step in [Step::Claimed, Step::Recorded] {
        assert_eq!(
            settle(step, Some(PooledStart::Queued)),
            Settle::Keep,
            "{step:?}"
        );
    }
}

#[test]
fn a_claim_a_crash_cut_off_is_forgotten_for_its_grant_to_run_again() {
    for start in [None, Some(PooledStart::Unqueued)] {
        let settled = settle(Step::Claimed, start);
        assert_eq!(settled, Settle::Forget, "{start:?}");
    }
}

#[test]
fn a_recorded_claim_whose_agent_started_or_launch_went_confirms_its_grant() {
    let started = settle(Step::Claimed, Some(PooledStart::Started));
    assert_eq!(started, Settle::Settled { recorded: true });
    for start in [Some(PooledStart::Started), Some(PooledStart::Unqueued)] {
        let settled = settle(Step::Recorded, start);
        assert_eq!(settled, Settle::Settled { recorded: true }, "{start:?}");
    }
    let removed = settle(Step::Recorded, None);
    assert_eq!(
        removed,
        Settle::Settled { recorded: false },
        "a removed space keeps no number at the hub"
    );
}

#[test]
fn a_bid_stays_until_the_hub_settles_it() {
    for start in [None, Some(PooledStart::Queued), Some(PooledStart::Unqueued)] {
        for step in [Step::Bidding, Step::Expired] {
            assert_eq!(settle(step, start), Settle::Keep, "{step:?} {start:?}");
        }
    }
}

#[test]
fn a_machine_in_no_hub_forgets_every_bid_and_job_claim_and_keeps_its_starts() {
    let job = Work::Job { memory: None };
    let bids = [Step::Bidding, Step::Expired, Step::Returning];
    for step in bids
        .into_iter()
        .chain([Step::Claimed, Step::Recorded, Step::Queued])
    {
        assert!(forgotten_without_hub(step, job), "{step:?}");
        let start = forgotten_without_hub(step, Work::Start);
        assert_eq!(start, bids.contains(&step), "{step:?}");
    }
}

#[test]
fn a_machine_in_no_hub_forgets_its_claims_of_spaces_handed_over() {
    for step in [Step::Bidding, Step::Expired, Step::Claimed] {
        assert!(forgotten_without_hub(step, Work::Handover), "{step:?}");
    }
}

#[test]
fn a_claim_of_a_space_handed_over_stays_while_the_hub_grants_or_its_import_runs() {
    let keep = SettleHandover::Keep;
    let absent = (false, Arrival::Absent);
    for bid in [Step::Bidding, Step::Expired] {
        assert_eq!(settle_handover(bid, false, absent), keep);
    }
    assert_eq!(settle_handover(Step::Claimed, true, absent), keep);
    let importing = (true, Arrival::Prepared);
    assert_eq!(settle_handover(Step::Claimed, false, importing), keep);
}

/// An import that a restart cut off from this daemon run sets the space up
/// before it queues the space's agents, which then start in the slot.
#[test]
fn a_claim_of_a_space_still_set_up_here_stays_after_a_restart() {
    let preparing = (false, Arrival::Preparing);
    let settled = settle_handover(Step::Claimed, false, preparing);
    assert_eq!(settled, SettleHandover::Keep);
}

/// Once neither the grant nor an import keeps it, a claim whose space is
/// here starts the space's agents in its slot, and any other goes.
#[test]
fn a_claim_of_a_space_handed_over_starts_its_agents_once_nothing_keeps_it() {
    let start = settle_handover(Step::Claimed, false, (false, Arrival::Prepared));
    assert_eq!(start, SettleHandover::Start);
    let gone = settle_handover(Step::Claimed, false, (false, Arrival::Absent));
    assert_eq!(gone, SettleHandover::Forget);
}

fn machine(id: &str, registered: bool) -> Machine {
    let repositories = match registered {
        true => vec![Registered {
            origin: origin(),
            ..Registered::default()
        }],
        false => Vec::new(),
    };
    Machine {
        id: id.to_owned().into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            repositories,
            ..Capacity::default()
        }),
        speed: None,
        exclusive: Default::default(),
    }
}

fn entry(space: &str, granted: bool) -> PoolEntry {
    PoolEntry {
        task: pooled_task(space, 3, "laptop", (None, 10)),
        pooled_at: UnixTime::from_seconds(10),
        grant: granted.then(|| Grant {
            machine: "desk".to_owned().into(),
            at: UnixTime::from_seconds(20),
            bid: None,
        }),
        stopped: false,
    }
}

#[test]
fn a_machine_is_offered_the_ungranted_tasks_it_fits_with_their_scarcity() {
    let joined = [
        machine("server", true),
        machine("mac", false),
        machine("desk", true),
    ];
    let entries = vec![entry("open", false), entry("granted", true)];
    let offers = offers(
        entries,
        Some(&joined[0]),
        (&joined, &Labels::default()),
        &Directory::default(),
    );
    let offered: Vec<_> = (offers.iter())
        .map(|offer| (offer.task.space.as_str(), offer.scarcity))
        .collect();
    assert_eq!(offered, [("open", 2)]);
}

/// A space handed over goes to any machine that fits it but the one it
/// leaves, which counts toward no scarcity.
#[test]
fn a_space_handed_over_is_no_offer_to_the_machine_it_leaves() {
    let joined = [machine("server", true), machine("desk", true)];
    let handed = PoolEntry {
        task: shoal_protocol::hub::pool::PooledTask {
            work: PooledWork::Handover {
                from: "desk".to_owned().into(),
                rank: shoal_protocol::rank::CarriedRank {
                    priority: None,
                    tier: shoal_protocol::rank::Tier::Started,
                    created_at: UnixTime::from_seconds(5),
                },
            },
            ..entry("handed", false).task
        },
        ..entry("handed", false)
    };
    let taken = |machine| {
        offers(
            vec![handed.clone()],
            Some(machine),
            (&joined, &Labels::default()),
            &Directory::default(),
        )
    };
    let on_server = taken(&joined[0]);
    let on_server: Vec<_> = (on_server.iter())
        .map(|offer| (offer.task.space.as_str(), offer.scarcity))
        .collect();
    assert_eq!(on_server, [("handed", 1)]);
    assert!(
        taken(&joined[1]).is_empty(),
        "the machine it leaves is offered it"
    );
}

#[test]
fn a_stopped_start_is_no_offer() {
    let joined = [machine("server", true)];
    let stopped = PoolEntry {
        stopped: true,
        ..entry("stopped", false)
    };
    let offers = offers(
        vec![stopped],
        Some(&joined[0]),
        (&joined, &Labels::default()),
        &Directory::default(),
    );
    assert!(offers.is_empty(), "{offers:?}");
}

#[test]
fn a_machine_without_the_repository_or_a_report_is_offered_nothing() {
    let joined = [machine("server", true), machine("mac", false)];
    let unlabelled = (&joined[..], &Labels::default());
    let none = Directory::default();
    assert!(
        offers(
            vec![entry("open", false)],
            Some(&joined[1]),
            unlabelled,
            &none
        )
        .is_empty()
    );
    assert!(offers(vec![entry("open", false)], None, unlabelled, &none).is_empty());
}

fn job_entry(space: &str, labels: &[&str]) -> PoolEntry {
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": labels},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let mut job_entry = entry(space, false);
    job_entry.task.work = PooledWork::CiJob { job: Box::new(job) };
    job_entry.task.request.origin = Some(origin());
    job_entry
}

fn origin() -> OriginKey {
    OriginKey::of("example.com/owner/repo")
}

fn polled(machines: &[(&str, &[&str])]) -> Labels {
    let mut labels = Labels::default();
    for (machine, polled) in machines {
        let polled = RunnerLabels {
            names: polled.iter().map(|label| (*label).to_owned()).collect(),
            workspace_containers: false,
        };
        labels.keep(&(*machine).to_owned().into(), &origin(), polled);
    }
    labels
}

#[test]
fn a_ci_job_is_offered_to_the_machines_whose_runners_poll_for_its_labels() {
    let joined = [
        machine("server", true),
        machine("desk", true),
        machine("mac", true),
    ];
    let labels = polled(&[
        ("server", &["linux", "shoal"]),
        ("desk", &["shoal"]),
        ("mac", &["macos"]),
    ]);
    let entries = || vec![job_entry("job", &["shoal"])];
    let offered = |at: usize| {
        let offers = offers(
            entries(),
            Some(&joined[at]),
            (&joined, &labels),
            &Directory::default(),
        );
        (offers.iter())
            .map(|offer| offer.scarcity)
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(0), [2], "offered with the machines that take it");
    assert_eq!(offered(1), [2]);
    assert!(offered(2).is_empty(), "a runner without the job's labels");
}

#[test]
fn a_machine_that_never_reported_a_repository_is_offered_none_of_its_jobs() {
    let joined = [machine("server", true), machine("desk", true)];
    let labels = polled(&[("server", &["shoal"])]);
    let offers = offers(
        vec![job_entry("job", &["shoal"])],
        Some(&joined[1]),
        (&joined, &labels),
        &Directory::default(),
    );
    assert!(offers.is_empty(), "{offers:?}");
}

fn room(heavy_free: u32, heavy_waiting: u32) -> Capacity {
    Capacity {
        heavy_free,
        heavy_waiting,
        ..Capacity::default()
    }
}

#[test]
fn a_machine_goes_dark_as_it_pauses_whatever_its_heavy_room() {
    assert!(admits(&room(1, 1)), "a full machine still admits work");
    let paused = Capacity {
        paused: Some(UnixTime::from_seconds(1)),
        ..room(2, 0)
    };
    assert!(!admits(&paused), "a paused machine admits none");
}

#[test]
fn a_granted_start_runs_unless_an_earlier_run_recorded_it_whole() {
    use super::{Record, record};
    assert_eq!(record(Step::Claimed, None), Record::Run);
    assert_eq!(
        record(Step::Claimed, Some(PooledStart::Unqueued)),
        Record::Again
    );
    for start in [PooledStart::Queued, PooledStart::Started] {
        assert_eq!(
            record(Step::Claimed, Some(start)),
            Record::Recorded,
            "{start:?}"
        );
    }
}

#[test]
fn a_replay_vouches_for_the_priority_the_pool_gave_its_start() {
    use shoal_protocol::hub::routing::{Vouched, VouchedSpace};
    let caller = Vouched::Space(VouchedSpace {
        space: "coordinator".to_owned().into(),
        reads_every_space: false,
        controls_every_space: false,
        permissions: shoal_protocol::config::permissions::Permissions::of_mode(
            shoal_protocol::config::permissions::PermissionsConfig::KEY_DEFAULTS,
        ),
        granted: None,
        read_only: false,
        priority: Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    });
    let priority = |caller: Vouched| match caller {
        Vouched::Space(vouched) => Some(vouched.priority),
        _ => None,
    };
    let raised = replayed_by(caller.clone(), Some(Priority::URGENT));
    assert_eq!(priority(raised), Some(Priority::URGENT));
    let lowered = replayed_by(caller.clone(), Some(Priority::LOW));
    assert_eq!(
        priority(lowered),
        Some(Priority::NORMAL),
        "it keeps its own"
    );
    assert_eq!(priority(replayed_by(caller, None)), Some(Priority::NORMAL));
}

#[test]
fn a_launch_cancelled_after_it_was_recorded_stays_cancelled() {
    use super::{Record, record};
    let unqueued = record(Step::Recorded, Some(PooledStart::Unqueued));
    assert_eq!(unqueued, Record::Recorded);
    assert_eq!(record(Step::Recorded, None), Record::Recorded);
}

#[test]
fn a_told_event_goes_past_pooled_spaces_to_the_nearest_recorded_one() {
    use shoal_protocol::hub::pool::PoolEntry;
    let pooled = |space: &str, parent: Option<&str>| {
        let mut task = pooled_task(space, 7, "laptop", (None, 10));
        task.parent = parent.unwrap_or(SpaceId::ROOT).to_owned().into();
        PoolEntry {
            task,
            pooled_at: UnixTime::from_seconds(10),
            grant: None,
            stopped: false,
        }
    };
    let id = |id: &str| SpaceId::from(id.to_owned());
    let entries = [
        pooled("b", Some("a")),
        pooled("c", Some("b")),
        pooled("top", None),
    ];
    assert_eq!(super::above_pool(&entries, &id("c")), id("a"));
    assert_eq!(super::above_pool(&entries, &id("a")), id("a"));
    assert_eq!(
        super::above_pool(&entries, &id("top")),
        SpaceId::root(),
        "space s0 takes it"
    );
}

#[test]
fn a_kept_cut_off_space_tells_how_its_agent_starts() {
    use super::kept_notice;
    let notice = kept_notice(7.into(), &"pooled".parse().unwrap());
    assert!(notice.contains("shoal start --in s7"), "{notice}");
}

#[test]
fn the_hub_holds_the_grants_it_lists() {
    use super::Grants;
    let (listed, other) = (
        SpaceId::from("listed".to_owned()),
        SpaceId::from("other".to_owned()),
    );
    let grants = Grants([(listed.clone(), Vec::new())].into());
    assert!(grants.hold(&listed));
    assert!(!grants.hold(&other), "a grant the hub dropped");
}

#[test]
fn a_grant_carries_its_assignees_to_its_settling() {
    use super::Grants;
    use shoal_protocol::hub::pool::CarriedLogin;
    let (listed, other) = (
        SpaceId::from("listed".to_owned()),
        SpaceId::from("other".to_owned()),
    );
    let carried = vec![CarriedLogin {
        url: "https://forge.example/team/repo/issues/7".parse().unwrap(),
        login: "shoal-user".to_owned(),
    }];
    let grants = Grants([(listed.clone(), carried.clone())].into());
    assert_eq!(grants.carried(&listed), carried);
    assert!(grants.carried(&other).is_empty());
}

#[test]
fn a_job_it_won_that_admission_holds_after_its_claim_stays_however_long_it_waits() {
    for (step, granted) in [(Step::Claimed, true), (Step::Recorded, false)] {
        let settled = settle_job(step, ClaimedJob::Waiting, granted, false);
        assert_eq!(settled, SettleJob::Keep, "{step:?}");
    }
}

#[test]
fn a_job_it_queued_itself_goes_back_as_it_waits() {
    let settled = settle_job(Step::Queued, ClaimedJob::Waiting, false, false);
    assert_eq!(settled, SettleJob::GiveBack);
}

#[test]
fn a_waiting_job_goes_back_at_once_as_its_machine_goes_dark_or_its_permits_fill() {
    for step in [Step::Claimed, Step::Recorded, Step::Queued] {
        let dark = settle_job(step, ClaimedJob::Waiting, false, true);
        assert_eq!(dark, SettleJob::GiveBack, "{step:?} as it goes dark");
        let held = settle_job(step, ClaimedJob::Held, false, false);
        assert_eq!(held, SettleJob::GiveBack, "{step:?} its permits hold");
    }
}

#[test]
fn a_bid_or_a_grant_not_queued_yet_waits_for_its_outcome_unless_the_machine_goes_dark() {
    for (step, granted) in [
        (Step::Bidding, false),
        (Step::Expired, false),
        (Step::Claimed, true),
    ] {
        let job = ClaimedJob::Gone;
        let kept = settle_job(step, job, granted, false);
        assert_eq!(kept, SettleJob::Keep, "{step:?}");
        let dark = settle_job(step, job, granted, true);
        assert_eq!(dark, SettleJob::Release, "{step:?}");
    }
}

#[test]
fn a_claim_not_queued_yet_whose_grant_the_hub_dropped_is_released() {
    let settled = settle_job(Step::Claimed, ClaimedJob::Gone, false, false);
    assert_eq!(settled, SettleJob::Release);
}

#[test]
fn a_started_job_stays_and_a_gone_one_is_released() {
    for step in [Step::Recorded, Step::Queued] {
        let started = settle_job(step, ClaimedJob::Started, false, true);
        assert_eq!(started, SettleJob::Forget, "{step:?}");
        let gone = settle_job(step, ClaimedJob::Gone, false, false);
        assert_eq!(gone, SettleJob::Release, "{step:?}");
    }
}

#[test]
fn a_granted_job_is_queued_only_where_it_stands_nowhere_here() {
    assert_eq!(record_job(ClaimedJob::Gone, true), RecordJob::Queue);
    for job in [ClaimedJob::Waiting, ClaimedJob::Held, ClaimedJob::Started] {
        assert_eq!(record_job(job, true), RecordJob::Confirm, "{job:?}");
    }
}

#[test]
fn a_granted_job_this_machine_s_runner_does_not_run_goes_back() {
    assert_eq!(record_job(ClaimedJob::Gone, false), RecordJob::GiveBack);
    assert_eq!(record_job(ClaimedJob::Waiting, false), RecordJob::Confirm);
}

fn listed(id: &str) -> shoal_protocol::hub::Member {
    shoal_protocol::hub::Member {
        name: format!("{id}-name"),
        ..shoal_protocol::hub::Member::unlisted(id.to_owned().into())
    }
}

#[test]
fn a_start_now_goes_to_the_named_machine_where_it_fits() {
    let task = pooled_task("pooled", 3, "laptop", (None, 10));
    let machines = [machine("server", true), machine("mac", false)];
    let labels = Labels::default();
    let named = |id: &str| starting_machine(&task, &machines, (Some(&listed(id)), &labels));
    assert_eq!(named("server").unwrap().as_str(), "server");
    let lacking = named("mac").unwrap_err();
    assert!(lacking.contains("lacks its repository"), "{lacking}");
    let offline = named("desk").unwrap_err();
    assert!(offline.contains("desk-name is offline"), "{offline}");
}

#[test]
fn a_start_now_without_a_machine_goes_where_placement_puts_it() {
    let task = pooled_task("pooled", 3, "laptop", (None, 10));
    let machines = [machine("mac", false), machine("server", true)];
    let labels = Labels::default();
    let placed = starting_machine(&task, &machines, (None, &labels));
    assert_eq!(placed.unwrap().as_str(), "server");
    assert!(starting_machine(&task, &machines[..1], (None, &labels)).is_err());
}

#[test]
fn a_job_now_goes_only_to_a_machine_whose_runner_takes_it() {
    let task = job_entry("job", &["shoal"]).task;
    let machines = [machine("server", true), machine("desk", true)];
    let labels = polled(&[("server", &["linux"]), ("desk", &["shoal"])]);
    let start = |named: Option<&str>| {
        let named = named.map(listed);
        starting_machine(&task, &machines, (named.as_ref(), &labels))
    };
    assert_eq!(start(None).unwrap().as_str(), "desk");
    assert_eq!(start(Some("desk")).unwrap().as_str(), "desk");
    let refused = start(Some("server")).unwrap_err();
    assert!(refused.contains("runner lacks"), "{refused}");
    let none = starting_machine(&task, &machines[..1], (None, &labels)).unwrap_err();
    assert!(none.contains("runner takes the job"), "{none}");
}

#[test]
fn a_job_started_now_has_started_whoever_started_it_first() {
    assert!(started_now(Ok(()), (false, ClaimedJob::Waiting)).is_ok());
    for job in [ClaimedJob::Waiting, ClaimedJob::Started] {
        let refused = || Err(anyhow::anyhow!("no entry"));
        assert!(started_now(refused(), (false, job)).is_ok(), "{job:?}");
    }
}

#[test]
fn a_job_started_now_fails_while_its_entry_waits_or_where_it_stands_nowhere() {
    let refused = || Err(anyhow::anyhow!("blocked"));
    let waits = started_now(refused(), (true, ClaimedJob::Waiting)).unwrap_err();
    assert_eq!(waits.to_string(), "blocked");
    let gone = started_now(Ok(()), (false, ClaimedJob::Gone)).unwrap_err();
    assert!(gone.to_string().contains("did not queue"), "{gone}");
}

/// A pooled start that copies the space `source`.
fn copying(space: &str, source: &str) -> PoolEntry {
    let mut copying = entry(space, false);
    if let PooledWork::Start { launch, .. } = &mut copying.task.work {
        launch.copy = Some(SpaceChoice::Space(source.parse().unwrap()));
    }
    copying
}

/// A directory that lists `space` with the number 7 on `machine`, or in
/// the pool where `machine` is none.
fn listing(space: &str, machine: Option<&str>) -> Directory {
    let listed: Listed = serde_json::from_value(serde_json::json!({
        "machine": machine.unwrap_or("hub"), "id": space, "number": 7, "name": space,
        "status": "queued", "pooled": machine.is_none(), "parent": SpaceId::ROOT,
        "reported_at": 0,
    }))
    .unwrap();
    let members = ["desk", "server"].map(|id| Member {
        name: format!("{id}-name"),
        ..Member::unlisted(id.to_owned().into())
    });
    let (spaces, pooled) = match machine {
        Some(_) => (vec![listed], Vec::new()),
        None => (Vec::new(), vec![listed]),
    };
    Directory {
        machines: members.into(),
        spaces,
        pooled,
        ..Directory::default()
    }
}

fn offered(offers: &[shoal_protocol::hub::pool::Offer]) -> Vec<(&str, u32)> {
    (offers.iter())
        .map(|offer| (offer.task.space.as_str(), offer.scarcity))
        .collect()
}

#[test]
fn a_copy_is_offered_only_to_the_machine_that_runs_its_source() {
    let joined = [machine("server", true), machine("desk", true)];
    let directory = listing("source", Some("desk"));
    let entries = || vec![copying("copy", "s7"), entry("open", false)];
    let on_desk = offers(
        entries(),
        Some(&joined[1]),
        (&joined, &Labels::default()),
        &directory,
    );
    assert_eq!(offered(&on_desk), [("copy", 1), ("open", 2)]);
    let on_server = offers(
        entries(),
        Some(&joined[0]),
        (&joined, &Labels::default()),
        &directory,
    );
    assert_eq!(offered(&on_server), [("open", 2)]);
}

#[test]
fn a_copy_of_a_pooled_space_is_offered_to_no_machine() {
    let joined = [machine("server", true), machine("desk", true)];
    let directory = listing("source", None);
    for machine in &joined {
        let offers = offers(
            vec![copying("copy", "s7")],
            Some(machine),
            (&joined, &Labels::default()),
            &directory,
        );
        assert!(offers.is_empty(), "{offers:?}");
    }
}

#[test]
fn a_copy_of_a_space_listed_nowhere_is_offered_as_any_start() {
    let joined = [machine("server", true), machine("desk", true)];
    let offers = offers(
        vec![copying("copy", "s7")],
        Some(&joined[0]),
        (&joined, &Labels::default()),
        &Directory::default(),
    );
    assert_eq!(offered(&offers), [("copy", 2)]);
}

#[test]
fn a_copy_starts_now_on_its_sources_machine_alone() {
    let directory = listing("source", Some("desk"));
    let followed = followed(&directory, &"s7".parse().unwrap());
    let owner = following_machine(&followed, None, &directory).unwrap();
    assert_eq!(owner.map(|owner| owner.id.as_str()), Some("desk"));
    let server = directory.machine(&"server".to_owned().into());
    let elsewhere = following_machine(&followed, server, &directory).unwrap_err();
    assert!(elsewhere.contains("of machine desk-name"), "{elsewhere}");
}

#[test]
fn a_copy_of_a_pooled_space_does_not_start_now() {
    let directory = listing("source", None);
    let followed = followed(&directory, &"s7".parse().unwrap());
    assert_eq!(followed, Followed::Pooled);
    let refused = following_machine(&followed, None, &directory).unwrap_err();
    assert!(refused.contains("once a machine claims"), "{refused}");
}

#[test]
fn a_copy_of_a_space_listed_nowhere_starts_where_it_is_named() {
    let directory = Directory::default();
    let followed = followed(&directory, &"s7".parse().unwrap());
    assert_eq!(followed, Followed::Gone);
    assert!(
        following_machine(&followed, None, &directory)
            .unwrap()
            .is_none()
    );
}

/// The machine a source's grant was confirmed to holds it before its
/// first report lists it.
#[test]
fn a_copy_of_a_space_claimed_before_its_first_report_follows_its_claimant() {
    let mut directory = listing("other", Some("server"));
    let source = SpaceId::from("source".to_owned());
    directory.claimed.push(Claimed {
        machine: "desk".to_owned().into(),
        space: source.clone(),
        number: Some(SpaceNumber::new(9)),
    });
    let desk = Followed::On("desk".to_owned().into());
    let by_id = shoal_protocol::space_names::SpaceSelector::id(&source);
    assert_eq!(followed(&directory, &by_id), desk);
    assert_eq!(followed(&directory, &"s9".parse().unwrap()), desk);
}

#[test]
fn only_the_machine_that_runs_a_copy_s_source_now_may_run_the_copy() {
    let (desk, server) = ("desk".to_owned().into(), "server".to_owned().into());
    let moved = Followed::On("desk".to_owned().into());
    assert!(runs_following(Some(&moved), &desk));
    assert!(!runs_following(Some(&moved), &server));
    assert!(!runs_following(Some(&Followed::Pooled), &desk));
    assert!(runs_following(Some(&Followed::Gone), &server));
    assert!(runs_following(None, &server));
}

#[test]
fn a_bid_stands_open_only_on_a_waiting_task_that_takes_bids() {
    let desk = "desk".to_owned().into();
    let laptop = "laptop".to_owned().into();
    let waiting = entry("waiting", false);
    assert_eq!(standing(Some(&waiting), &desk), Standing::Open);
    let granted = entry("granted", true);
    let revision = granted.task.blocker_revision();
    assert_eq!(
        standing(Some(&granted), &desk),
        Standing::Granted {
            revision,
            bid: None
        }
    );
    assert_eq!(standing(Some(&granted), &laptop), Standing::Lost);
    assert_eq!(standing(None, &desk), Standing::Lost);
}

#[test]
fn a_bid_on_a_stopped_task_loses() {
    let stopped = PoolEntry {
        stopped: true,
        ..entry("stopped", false)
    };
    let desk = "desk".to_owned().into();
    assert_eq!(standing(Some(&stopped), &desk), Standing::Lost);
}

#[test]
fn only_a_bid_whose_end_is_unknown_keeps_its_claim_without_room() {
    assert!(matches!(after_bid(Heard::Lost), AfterBid::Lose));
    assert!(matches!(after_bid(Heard::Unsent), AfterBid::Lose));
    assert!(matches!(after_bid(Heard::Nothing), AfterBid::Expire));
    let won = Heard::Won {
        task: Box::new(entry("won", false).task),
        bid: None,
    };
    assert!(matches!(after_bid(won), AfterBid::Win { .. }));
}

#[test]
fn an_answer_records_a_win_only_for_the_attempt_it_names() {
    let claim = |step| Claim {
        space: "won".to_owned().into(),
        step,
        work: Work::Start,
        repository: None,
        blocker_revision: 0,
        bid: Some("newer".to_owned().into()),
        asked_at_once: false,
    };
    let (newer, older) = ("newer".to_owned().into(), "older".to_owned().into());
    assert!(records_win(&claim(Step::Claimed), Some(&newer)));
    assert!(!records_win(&claim(Step::Claimed), Some(&older)));
    // The hub granted the machine the task, whichever of its bids won it.
    assert!(records_win(&claim(Step::Expired), Some(&older)));
    for settled in [Step::Bidding, Step::Recorded, Step::Queued] {
        assert!(!records_win(&claim(settled), Some(&newer)), "{settled:?}");
    }
}

#[test]
fn a_returned_grant_s_claim_stays_until_the_hub_has_the_task() {
    let returning = |granted| settle_job(Step::Returning, ClaimedJob::Gone, granted, false);
    assert_eq!(returning(true), SettleJob::Keep);
    assert_eq!(returning(false), SettleJob::Forget);
    // The claim of a start stays as long as the hub's grants hold it.
    assert_eq!(settle(Step::Returning, None), Settle::Forget);
}
