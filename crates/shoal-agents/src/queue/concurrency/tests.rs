use shoal_daemon_base::run_usage::{Floors, JobFloor, RecordedJobCost};
use shoal_protocol::runs::{EstimateSource, Margin};

use super::*;

const GIB: u64 = 1 << 30;

/// A build of `name` whose jobs cost a GiB each, granted `granted`
/// tokens, all of them held, holding what its jobs cost.
fn build(name: &str, granted: u32) -> (QueueEntryId, Controlled) {
    let build = Controlled {
        per_job: PerJob::flat(GIB, 0, 0),
        jobserver: true,
        granted,
        reported: Tokens {
            granted,
            circulating: granted,
            idle: 0,
        },
        at_start: 0,
        young_jobs: 0,
        using: u64::from(granted + 1) * GIB,
        ends_in: None,
    };
    (id(name), build)
}

/// A healthy pass's room of `left` bytes, with nothing waiting.
fn room(left: u64) -> Room {
    Room {
        free: Some(left),
        overcommitted: 0,
        booking: None,
        booked_band: None,
        behind_unestimated: false,
    }
}

fn id(name: &str) -> QueueEntryId {
    name.to_owned().into()
}

/// The tokens a pass grants the running `builds`.
fn grants(
    builds: &[(QueueEntryId, Controlled)],
    memory: Memory,
    mut room: Room,
    token_cap: u32,
) -> Vec<(QueueEntryId, u32)> {
    tokens(builds, memory, &mut room, (token_cap, &|_| false))
}

#[test]
fn a_build_gets_no_token_whose_job_does_not_fit() {
    let builds = [build("a", 2)];
    assert_eq!(grants(&builds, Memory::Healthy, room(GIB), 15), Vec::new());
    assert_eq!(
        grants(&builds, Memory::Healthy, room(GIB + 1), 15),
        vec![(id("a"), 3)]
    );
}

#[test]
fn tokens_go_to_the_highest_ranked_build_first() {
    let builds = [build("first", 1), build("second", 1)];
    let granted = grants(&builds, Memory::Healthy, room(GIB + GIB / 2), 15);
    assert_eq!(granted, vec![(id("first"), 2)]);
}

#[test]
fn a_build_whose_fifo_holds_a_token_gets_no_more() {
    let mut build = build("a", 2);
    build.1.reported.idle = 1;
    assert_eq!(
        grants(&[build], Memory::Healthy, room(8 * GIB), 15),
        Vec::new()
    );
}

#[test]
fn a_build_gets_at_most_a_token_for_each_core_beside_its_own_job() {
    let builds = [build("a", 15)];
    assert_eq!(
        grants(&builds, Memory::Healthy, room(64 * GIB), 15),
        Vec::new()
    );
}

#[test]
fn a_warning_that_begins_halves_every_build_s_tokens() {
    let builds = [build("a", 7), build("b", 1), build("c", 0)];
    let warned = Memory::Warning { began: true };
    let halved = grants(&builds, warned, room(0), 15);
    assert_eq!(halved, vec![(id("a"), 3), (id("b"), 0)]);
    let still = Memory::Warning { began: false };
    assert_eq!(grants(&builds, still, room(64 * GIB), 15), Vec::new());
}

#[test]
fn a_deficit_takes_tokens_from_the_lowest_ranked_builds_first() {
    let builds = [build("first", 4), build("second", 2)];
    let short = Room {
        overcommitted: 3 * GIB,
        ..room(0)
    };
    let shed = grants(&builds, Memory::Healthy, short, 15);
    assert_eq!(shed, vec![(id("second"), 0), (id("first"), 3)]);
}

#[test]
fn a_deficit_cuts_past_grants_a_floor_counts_alike_to_one_that_frees_memory() {
    let model = JobModel {
        base: 4 * GIB,
        per_job: GIB,
        fitted_jobs: 8,
        margin_per_job: 0,
        errors: EstimateSource::Own,
        floors: [JobFloor {
            jobs: 2,
            bytes: 20 * GIB,
        }]
        .into_iter()
        .collect(),
    };
    let mut floored = build("a", 7);
    floored.1.per_job = PerJob {
        model: Some(model),
        ..PerJob::flat(GIB, 0, 0)
    };
    let short = Room {
        overcommitted: 10 * GIB,
        ..room(0)
    };

    let shed = grants(&[floored], Memory::Healthy, short, 15);

    assert_eq!(
        shed,
        vec![(id("a"), 0)],
        "two to eight jobs all count at 20 GiB"
    );
}

#[test]
fn tokens_yet_to_come_back_cover_a_deficit_first() {
    let mut shrinking = build("a", 2);
    shrinking.1.reported.circulating = 4;
    let short = Room {
        overcommitted: 3 * GIB,
        ..room(0)
    };
    let shed = grants(&[shrinking], Memory::Healthy, short, 15);
    assert_eq!(shed, vec![(id("a"), 1)]);
}

#[test]
fn a_job_fits_beside_a_booking_only_in_what_it_leaves() {
    let builds = [build("a", 1)];
    let booked = |spare| Room {
        booking: Some(Booking::At {
            after: Duration::from_secs(600),
            spare,
        }),
        ..room(8 * GIB)
    };
    assert_eq!(
        grants(&builds, Memory::Healthy, booked(GIB / 2), 15),
        Vec::new()
    );
    let beside = grants(&builds, Memory::Healthy, booked(2 * GIB), 15);
    assert_eq!(beside, vec![(id("a"), 2)]);
}

#[test]
fn a_build_that_ends_before_the_booking_grows_past_it() {
    let mut build = build("a", 1);
    build.1.ends_in = Some(Duration::from_secs(60));
    let booked = Room {
        booking: Some(Booking::At {
            after: Duration::from_secs(600),
            spare: 0,
        }),
        ..room(8 * GIB)
    };
    assert_eq!(
        grants(&[build], Memory::Healthy, booked, 15),
        vec![(id("a"), 2)]
    );
}

#[test]
fn no_build_grows_behind_one_waiting_without_an_estimate() {
    let behind = Room {
        behind_unestimated: true,
        ..room(8 * GIB)
    };
    assert_eq!(
        grants(&[build("a", 1)], Memory::Healthy, behind, 15),
        Vec::new()
    );
}

#[test]
fn a_young_job_counts_at_its_cost_beside_what_the_build_holds() {
    let (_, mut build) = build("a", 2);
    build.young_jobs = 1;
    build.using = 5 * GIB;
    assert_eq!(build.expected(), 6 * GIB);
}

/// An estimate of `memory` bytes, `margin` of them for how far its
/// predictions miss.
fn estimate(memory: u64, margin: u64) -> Estimate {
    Estimate {
        memory,
        source: EstimateSource::Own,
        margin: Some(Margin {
            memory: margin,
            errors: EstimateSource::Own,
        }),
        duration: None,
    }
}

#[test]
fn a_build_counts_its_jobs_at_the_cost_its_runs_recorded() {
    let jobs = Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: 2 * GIB,
            source: EstimateSource::Own,
        }),
        reads_fifo: Some(true),
        model: None,
        prediction: None,
    };
    let per_job = PerJob::of(&estimate(20 * GIB, GIB), jobs, 16);
    assert_eq!(per_job.expected(1, 0, 0), 3 * GIB);
    assert_eq!(per_job.expected(4, 0, 0), 9 * GIB);
}

/// A key's runs' job cost of `bytes`, which its repository's runs recorded,
/// under a jobserver its tools read.
fn repository_job_cost(bytes: u64) -> Jobs {
    Jobs {
        job_cost: Some(RecordedJobCost {
            bytes,
            source: EstimateSource::Repository,
        }),
        reads_fifo: Some(true),
        model: None,
        prediction: None,
    }
}

#[test]
fn a_repository_job_cost_past_a_build_s_estimate_counts_one_job_at_that_estimate() {
    let small = estimate(4 * GIB + 4 * GIB / 5, GIB + GIB / 5);
    let per_job = PerJob::of(&small, repository_job_cost(21 * GIB), 16);

    assert_eq!(per_job.expected(1, 0, 0), small.memory, "not 21 GiB");
    let past = per_job.expected(3, 0, 0) - per_job.expected(2, 0, 0);
    assert_eq!(past, small.central(), "a token past one job");
}

#[test]
fn a_build_whose_runs_never_took_a_token_counts_at_its_whole_estimate() {
    let jobs = Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: GIB,
            source: EstimateSource::Own,
        }),
        reads_fifo: Some(false),
        model: None,
        prediction: None,
    };
    let per_job = PerJob::of(&estimate(6 * GIB, GIB), jobs, 16);
    assert_eq!(per_job.expected(1, 0, 0), 6 * GIB);
}

/// The model #5867's `rust (fmt, clippy, test)` runs at one job make: they
/// peaked at 5.9 to 6.5 GiB, so its fit holds 6.2 GiB there and a job
/// costs no more up to one; the job cost its runs recorded is their
/// highest peak at one job. No step showed whether its clients read the
/// fifo.
fn one_job_model() -> Jobs {
    Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: 6 * GIB + GIB / 2,
            source: EstimateSource::Own,
        }),
        reads_fifo: None,
        model: Some(JobModel {
            base: 6 * GIB + GIB / 5,
            per_job: 0,
            fitted_jobs: 1,
            margin_per_job: GIB,
            errors: EstimateSource::Repository,
            floors: Floors::default(),
        }),
        prediction: None,
    }
}

#[test]
fn a_build_whose_runs_ran_one_job_counts_at_them_rather_than_its_whole_estimate() {
    let whole = estimate(26 * GIB + GIB / 2, 14 * GIB + 3 * GIB / 4);
    let free = 21 * GIB + GIB / 10;
    let unfitted = Jobs {
        model: None,
        ..one_job_model()
    };
    let at_one_job = PerJob::of(&whole, unfitted, 16).expected(1, 0, 0);
    assert_eq!(at_one_job, 6 * GIB + GIB / 2 + whole.margin.unwrap().memory);
    assert!(at_one_job > free, "its whole margin keeps it waiting");

    let per_job = PerJob::of(&whole, one_job_model(), 16);

    assert_eq!(per_job.expected(1, 0, 0), 7 * GIB + GIB / 5);
    let past = per_job.expected(2, 0, 0) - per_job.expected(1, 0, 0);
    assert_eq!(past, 6 * GIB + GIB / 2 + GIB, "the job cost and its margin");
}

#[test]
fn a_fitted_build_counts_its_overhead_once_and_its_jobs_up_to_those_it_ran() {
    let mut jobs = one_job_model();
    jobs.model = jobs.model.map(|model| JobModel {
        base: 4 * GIB,
        per_job: GIB,
        fitted_jobs: 8,
        margin_per_job: GIB / 4,
        ..model
    });
    let per_job = PerJob::of(&estimate(26 * GIB, 14 * GIB), jobs, 16);

    assert_eq!(per_job.expected(4, 0, 0), 9 * GIB);
    assert_eq!(
        per_job.expected(9, 0, 0),
        12 * GIB + 6 * GIB + GIB / 2 + 9 * GIB / 4
    );
    assert_eq!(
        per_job.expected(4, 4, 0),
        9 * GIB,
        "young jobs cost what they add"
    );
}

#[test]
fn a_stop_raises_what_a_build_needs_at_its_jobs_and_more() {
    let mut jobs = one_job_model();
    jobs.model = jobs.model.map(|model| JobModel {
        floors: [JobFloor {
            jobs: 2,
            bytes: 20 * GIB,
        }]
        .into_iter()
        .collect(),
        ..model
    });
    let per_job = PerJob::of(&estimate(26 * GIB, 14 * GIB), jobs, 16);

    assert_eq!(per_job.expected(1, 0, 0), 7 * GIB + GIB / 5);
    assert_eq!(per_job.expected(2, 0, 0), 20 * GIB);
}

#[test]
fn a_prediction_lowers_what_each_job_of_a_fitted_build_costs() {
    let per_job = PerJob::of(&estimate(26 * GIB, 14 * GIB), one_job_model(), 16);
    let prediction = shoal_curves::Prediction {
        per_unit: 2 * GIB,
        neighbours: 3,
        missed_by: None,
    };

    let predicted = per_job.predicted(&prediction);

    assert_eq!(predicted.expected(1, 0, 0), 3 * GIB);
    assert_eq!(predicted.expected(3, 0, 0), 9 * GIB);
}

#[test]
fn a_fitted_build_whose_key_predictions_missed_little_counts_with_that_margin() {
    let per_job = PerJob::of(&estimate(26 * GIB, 14 * GIB), one_job_model(), 16);
    let prediction = shoal_curves::Prediction {
        per_unit: 2 * GIB,
        neighbours: 3,
        missed_by: Some(GIB / 4),
    };

    let predicted = per_job.predicted(&prediction);

    assert_eq!(predicted.margin(3), GIB / 4, "in place of a GiB a job");
    assert_eq!(predicted.expected(3, 0, 0), 6 * GIB + GIB / 4);
}

#[test]
fn without_a_recorded_job_cost_the_estimate_covers_a_job_on_each_core() {
    let per_job = PerJob::of(&estimate(17 * GIB, GIB), Jobs::default(), 16);
    assert_eq!(per_job.expected(1, 0, 0), 17 * GIB);
    assert_eq!(per_job.expected(16, 0, 0), 17 * GIB);
    // So its tokens need no room until they pass the cores.
    let mut build = build("a", 3);
    build.1.per_job = per_job;
    assert_eq!(
        grants(&[build], Memory::Healthy, room(0), 15),
        vec![(id("a"), 4)]
    );
}

/// A waiting build of `name` whose jobs cost a GiB each.
fn starting(name: &str) -> (QueueEntryId, Starting) {
    let per_job = PerJob::flat(GIB, 0, 0);
    let starting = Starting {
        per_job,
        runs_for: None,
    };
    (id(name), starting)
}

fn jobs_at_start(jobs: &JobsOfBuilds, room: Room) -> Vec<(QueueEntryId, u32)> {
    let admitted: Vec<_> = jobs.starting.iter().map(|(id, _)| id.clone()).collect();
    jobs.grants(room, &admitted).at_start
}

#[test]
fn a_starting_build_takes_every_job_that_fits_at_once() {
    let jobs = JobsOfBuilds {
        starting: vec![starting("s")],
        token_cap: 15,
        ..JobsOfBuilds::default()
    };
    assert_eq!(
        jobs_at_start(&jobs, room(3 * GIB + GIB / 2)),
        vec![(id("s"), 4)]
    );
    assert_eq!(
        jobs_at_start(&jobs, room(64 * GIB)),
        vec![(id("s"), 16)],
        "at most a job for each core"
    );
}

#[test]
fn a_starting_build_takes_what_the_running_builds_tokens_leave() {
    let jobs = JobsOfBuilds {
        highest_ranked_first: vec![(Build::Run(id("a")), build("a", 1).1)],
        starting: vec![starting("s")],
        memory: Memory::Healthy,
        token_cap: 15,
        bands: HashMap::new(),
    };
    let granted = jobs.grants(room(2 * GIB + GIB / 2), &[id("s")]);
    assert_eq!(granted.tokens, vec![(Build::Run(id("a")), 2)]);
    assert_eq!(granted.at_start, vec![(id("s"), 2)]);
    assert_eq!(
        jobs.grants(room(64 * GIB), &[]).at_start,
        Vec::new(),
        "a build the pass did not admit takes nothing"
    );
}

#[test]
fn a_build_starting_under_pressure_runs_one_job() {
    let warned = JobsOfBuilds {
        starting: vec![starting("s")],
        memory: Memory::Warning { began: false },
        token_cap: 15,
        ..JobsOfBuilds::default()
    };
    assert_eq!(jobs_at_start(&warned, room(64 * GIB)), vec![(id("s"), 1)]);
    let overcommitted = Room {
        overcommitted: GIB,
        ..room(64 * GIB)
    };
    let healthy = JobsOfBuilds {
        memory: Memory::Healthy,
        ..warned
    };
    assert_eq!(jobs_at_start(&healthy, overcommitted), vec![(id("s"), 1)]);
}

#[test]
fn a_build_counts_at_no_fewer_jobs_than_it_started_with() {
    let (_, mut build) = build("a", 1);
    build.at_start = 4;
    build.using = 0;
    assert_eq!(build.expected(), 4 * GIB);
    assert_eq!(
        grants(
            &[(id("a"), build.clone())],
            Memory::Healthy,
            room(GIB / 2),
            15
        ),
        vec![(id("a"), 2)],
        "a token below its start's jobs needs no room"
    );
    assert_eq!(
        grants(
            &[(id("a"), build)],
            Memory::Healthy,
            Room {
                overcommitted: GIB,
                ..room(0)
            },
            15
        ),
        Vec::new(),
        "cutting a token below its start's jobs frees nothing"
    );
}

#[test]
fn a_build_without_a_jobserver_takes_no_tokens() {
    let (_, mut build) = build("a", 0);
    build.jobserver = false;
    build.at_start = 3;
    assert_eq!(
        grants(&[(id("a"), build)], Memory::Healthy, room(64 * GIB), 15),
        Vec::new()
    );
}

fn running_builds() -> impl proptest::strategy::Strategy<Value = Vec<(QueueEntryId, Controlled)>> {
    use proptest::prelude::*;
    let build = (
        0..16u32,
        0..4u32,
        0..3u32,
        0..4u32,
        0..24u64,
        1..4u64,
        any::<bool>(),
    );
    let build = build.prop_map(
        |(granted, beyond, idle, young, using, cost, whole)| Controlled {
            per_job: PerJob::flat(cost * GIB, GIB / 2, if whole { 12 * GIB } else { 0 }),
            jobserver: true,
            granted,
            reported: Tokens {
                granted,
                circulating: granted + beyond,
                idle: idle.min(granted + beyond),
            },
            at_start: 0,
            young_jobs: young,
            using: using * GIB,
            ends_in: None,
        },
    );
    proptest::collection::vec(build, 0..6).prop_map(|builds| {
        (0..)
            .zip(builds)
            .map(|(n, build)| (id(&format!("b{n}")), build))
            .collect()
    })
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn granted_jobs_fit_the_room_and_the_cap(
        builds in running_builds(),
        free in 0..64u64,
        cap in 0..16u32,
    ) {
        let granted = grants(&builds, Memory::Healthy, room(free * GIB), cap);
        let mut cost = 0;
        for (id, tokens) in &granted {
            let (_, build) = builds.iter().find(|(build, _)| build == id).unwrap();
            proptest::prop_assert_eq!(*tokens, build.granted + 1);
            proptest::prop_assert!(*tokens <= cap, "{tokens} past {cap}");
            proptest::prop_assert!(build.would_run_more(), "{id} had idle tokens");
            cost += build.cost_of_one_more();
        }
        proptest::prop_assert!(cost <= free * GIB, "{cost} granted of {free} GiB");
    }

    #[test]
    fn a_skipped_build_ranks_below_none_that_got_a_costlier_job(
        builds in running_builds(),
        free in 0..64u64,
    ) {
        let granted = grants(&builds, Memory::Healthy, room(free * GIB), 15);
        let got = |id: &QueueEntryId| granted.iter().any(|(granted, _)| granted == id);
        for (rank, (skipped, build)) in builds.iter().enumerate() {
            if got(skipped) || !build.would_run_more() || build.granted >= 15 {
                continue;
            }
            let below = &builds[rank + 1..];
            let costlier = below.iter().find(|(id, lower)| {
                got(id) && lower.cost_of_one_more() >= build.cost_of_one_more()
            });
            proptest::prop_assert!(costlier.is_none(), "{costlier:?} passed {skipped}");
        }
    }

    #[test]
    fn a_warning_that_begins_halves_and_an_overcommit_only_cuts(
        builds in running_builds(),
        overcommitted in 1..32u64,
    ) {
        let began = grants(&builds, Memory::Warning { began: true }, room(0), 15);
        for (id, tokens) in &began {
            let (_, build) = builds.iter().find(|(build, _)| build == id).unwrap();
            proptest::prop_assert_eq!(*tokens, build.granted / 2);
        }
        let over = Room { overcommitted: overcommitted * GIB, ..room(64 * GIB) };
        for (id, tokens) in grants(&builds, Memory::Healthy, over, 15) {
            let (_, build) = builds.iter().find(|(build, _)| *build == id).unwrap();
            proptest::prop_assert!(tokens < build.granted, "{id} rose to {tokens}");
        }
    }
}

#[test]
fn a_build_sheds_only_tokens_beyond_the_jobs_it_started_with() {
    let (_, mut build) = build("build", 3);
    build.reported.circulating = 7;
    assert!(build.sheds(), "{build:?}");

    build.at_start = 8;
    assert!(!build.sheds(), "{build:?}");
}

/// A running build's grants beside a build that waits for memory, booked
/// now with nothing to spare, as a pass with a backlog sees it: the
/// running build ranks in `running`, the booked one in `booked`.
fn beside_a_booking_now(running: Band, booked: Band) -> Vec<(Build, u32)> {
    let (_, controlled) = build("a", 1);
    let builds = vec![(Build::Run(id("a")), controlled)];
    let jobs = JobsOfBuilds {
        bands: HashMap::from([(Build::Run(id("a")), running)]),
        token_cap: 15,
        ..JobsOfBuilds::new(builds, (Memory::Healthy, Vec::new()))
    };
    let room = Room {
        booking: Some(Booking::now(0)),
        booked_band: Some(booked),
        ..room(8 * GIB)
    };
    jobs.grants(room, &[]).tokens
}

fn ranked(priority: shoal_protocol::priority::Priority) -> Band {
    Band::Ranked {
        priority,
        tier: shoal_protocol::rank::Tier::Finishing,
    }
}

/// A running build of the waiting build's band or above takes the memory
/// that build waits for, as its running memory does, so its jobs grow
/// past the booking. One the booked build outranks waits as a start below
/// the booking does, so the booked build keeps its turn.
#[test]
fn a_running_build_of_the_booked_band_or_above_grows_past_its_booking() {
    use shoal_protocol::priority::Priority;
    let (high, normal) = (ranked(Priority::URGENT), ranked(Priority::NORMAL));
    let grown = [(Build::Run(id("a")), 2)];
    assert_eq!(beside_a_booking_now(high, normal), grown);
    assert_eq!(beside_a_booking_now(normal, normal), grown);
    assert!(beside_a_booking_now(normal, high).is_empty());
}

/// Behind a waiting build without an estimate, nothing grows, whatever
/// its rank: that build's need is unknown.
#[test]
fn no_build_grows_behind_a_build_without_an_estimate() {
    use shoal_protocol::priority::Priority;
    let (_, controlled) = build("a", 1);
    let jobs = JobsOfBuilds {
        bands: HashMap::from([(Build::Run(id("a")), ranked(Priority::URGENT))]),
        token_cap: 15,
        ..JobsOfBuilds::new(
            vec![(Build::Run(id("a")), controlled)],
            (Memory::Healthy, Vec::new()),
        )
    };
    let room = Room {
        behind_unestimated: true,
        booked_band: Some(ranked(Priority::NORMAL)),
        ..room(8 * GIB)
    };
    assert!(jobs.grants(room, &[]).tokens.is_empty());
}

/// A running build that keeps its rank over the booked one grows past the
/// booking, and what its jobs hold past the booking leaves less beside the
/// booked build: a lower-ranked build's job then no longer fits there.
#[test]
fn a_higher_ranked_build_s_growth_leaves_less_beside_the_booking() {
    use shoal_protocol::priority::Priority;
    let costing = |name: &str, job_cost| {
        let (_, controlled) = build(name, 1);
        let controlled = Controlled {
            per_job: PerJob {
                job_cost,
                ..controlled.per_job
            },
            ..controlled
        };
        (Build::Run(id(name)), controlled)
    };
    let (high, low) = (costing("high", 3 * GIB), costing("low", 2 * GIB));
    let jobs = JobsOfBuilds {
        bands: HashMap::from([
            (high.0.clone(), ranked(Priority::URGENT)),
            (low.0.clone(), ranked(Priority::LOW)),
        ]),
        token_cap: 15,
        ..JobsOfBuilds::new(vec![high.clone(), low], (Memory::Healthy, Vec::new()))
    };
    let room = Room {
        booking: Some(Booking::At {
            after: Duration::from_secs(600),
            spare: 4 * GIB - 1,
        }),
        booked_band: Some(ranked(Priority::NORMAL)),
        ..room(6 * GIB + 1)
    };
    assert_eq!(jobs.grants(room, &[]).tokens, [(high.0, 2)]);
}

/// Growth of a higher-ranked build predicted to end before the booking has
/// given its jobs back by then, so the booked build keeps its whole spare,
/// and a lower-ranked build's job still fits beside it.
#[test]
fn growth_that_ends_before_the_booking_leaves_its_spare_whole() {
    use shoal_protocol::priority::Priority;
    let costing = |name: &str, job_cost, ends_in| {
        let (_, controlled) = build(name, 1);
        let controlled = Controlled {
            per_job: PerJob {
                job_cost,
                ..controlled.per_job
            },
            ends_in,
            ..controlled
        };
        (Build::Run(id(name)), controlled)
    };
    let high = costing("high", 3 * GIB, Some(Duration::from_secs(60)));
    let low = costing("low", 2 * GIB, None);
    let jobs = JobsOfBuilds {
        bands: HashMap::from([
            (high.0.clone(), ranked(Priority::URGENT)),
            (low.0.clone(), ranked(Priority::LOW)),
        ]),
        token_cap: 15,
        ..JobsOfBuilds::new(
            vec![high.clone(), low.clone()],
            (Memory::Healthy, Vec::new()),
        )
    };
    let room = Room {
        booking: Some(Booking::At {
            after: Duration::from_secs(600),
            spare: 4 * GIB - 1,
        }),
        booked_band: Some(ranked(Priority::NORMAL)),
        ..room(6 * GIB + 1)
    };
    assert_eq!(jobs.grants(room, &[]).tokens, [(high.0, 2), (low.0, 2)]);
}

/// devmini's `test-affected` on 24 December 2026: its prediction's margin
/// was the 185 GiB one runaway run used beyond its own prediction, which
/// admission counted every later run at.
#[test]
fn a_prediction_whose_margin_outgrows_the_runs_never_raises_the_count() {
    let per_job = PerJob::of(&estimate(26 * GIB, 14 * GIB), one_job_model(), 16);
    let prediction = shoal_curves::Prediction {
        per_unit: 5 * GIB,
        neighbours: 5,
        missed_by: Some(185 * GIB),
    };
    let predicted = per_job.predicted(&prediction);

    for jobs in 1..=4 {
        assert_eq!(
            predicted.count(jobs, 0, 3 * GIB),
            per_job.count(jobs, 0, 3 * GIB),
            "at {jobs} jobs"
        );
    }
}

mod bound {
    use proptest::prelude::*;
    use shoal_daemon_base::run_usage::{Floors, JobFloor, JobModel};
    use shoal_protocol::runs::EstimateSource;

    use super::{GIB, PerJob};

    fn bytes() -> impl Strategy<Value = u64> {
        0..64 * GIB
    }

    fn floors() -> impl Strategy<Value = Floors> {
        proptest::collection::vec((1..16u32, bytes()), 0..3).prop_map(|floors| {
            (floors.into_iter())
                .map(|(jobs, bytes)| JobFloor { jobs, bytes })
                .collect()
        })
    }

    fn model() -> impl Strategy<Value = JobModel> {
        (bytes(), 0..8 * GIB, 1..16u32, 0..8 * GIB, floors()).prop_map(
            |(base, per_job, fitted_jobs, margin_per_job, floors)| JobModel {
                base,
                per_job,
                fitted_jobs,
                margin_per_job,
                errors: EstimateSource::Own,
                floors,
            },
        )
    }

    fn prediction() -> impl Strategy<Value = shoal_curves::Prediction> {
        (bytes(), 1..6usize, proptest::option::of(0..256 * GIB)).prop_map(
            |(per_unit, neighbours, missed_by)| shoal_curves::Prediction {
                per_unit,
                neighbours,
                missed_by,
            },
        )
    }

    fn per_job() -> impl Strategy<Value = PerJob> {
        (0..16 * GIB, bytes(), bytes(), proptest::option::of(model())).prop_map(
            |(job_cost, margin, at_least, model)| PerJob {
                model,
                ..PerJob::flat(job_cost, margin, at_least)
            },
        )
    }

    proptest! {
        /// Whatever it predicts, a prediction never counts a build above
        /// what its key's runs count it at with the same jobs, nor below
        /// what it holds, and its margin is part of its count.
        #[test]
        fn a_prediction_only_lowers_a_count(
            per_job in per_job(),
            prediction in prediction(),
            jobs in 1..32u32,
            young in 0..32u32,
            using in bytes(),
        ) {
            let young = young.min(jobs);
            let without = per_job.count(jobs, young, using);
            let with = per_job.predicted(&prediction).count(jobs, young, using);
            prop_assert!(with.memory <= without.memory);
            prop_assert!(with.memory >= using);
            prop_assert!(with.margin <= with.memory);
            prop_assert_eq!(
                per_job.predicted(&prediction).counted(jobs).zip(per_job.counted(jobs))
                    .is_none_or(|(with, without)| with <= without),
                true
            );
        }
    }
}
