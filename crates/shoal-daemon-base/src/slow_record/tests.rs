use std::time::Duration;

use shoal_protocol::profile::{self, Kind, Source};
use tokio::time::sleep;

use super::log_lines::{LOG_WINDOW, LOGGED_PER_WINDOW, LogLimit, line};
use super::*;
use shoal_protocol::slow_units::UnitKind;

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// The units `record` keeps whose subject is `subject`.
fn kept(record: &SlowRecord, subject: &str) -> Vec<SlowUnit> {
    (record.newest_first().into_iter())
        .filter(|unit| unit.subject == subject)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_slow_unit_is_kept_with_where_its_time_went() {
    let record = SlowRecord::default();
    let unit = Unit::new(UnitKind::Request, "slow_request");
    let learned = unit.learned.clone();
    let work = async {
        learned.set(SpaceId::from("space"));
        profile::step(Kind::StoreRun, millis(150), || Source::Named("read"));
        sleep(millis(200)).await;
    };

    record.timed(unit, &None, work).await;

    let [unit] = &kept(&record, "slow_request")[..] else {
        panic!("one slow unit: {:?}", kept(&record, "slow_request"));
    };
    assert_eq!(unit.kind, UnitKind::Request);
    assert_eq!(unit.space, Some(SpaceId::from("space")));
    assert_eq!(unit.total_ms, 200.0);
    assert_eq!(
        (unit.kinds[0].kind, unit.kinds[0].ms),
        (Kind::StoreRun, 150.0)
    );
    assert_eq!(unit.steps[0].source, "read");
}

#[tokio::test(start_paused = true)]
async fn a_unit_keeps_the_steps_of_each_part_in_one_tally() {
    let record = SlowRecord::default();
    let mut timing = Unit::pass("scan").start();
    for source in ["read", "write"] {
        let part = async {
            profile::step(Kind::StoreRun, millis(60), || Source::Named(source));
            sleep(millis(60)).await;
        };
        timing.run(&None, part).await;
    }
    record.record(timing).await;

    let units = record.newest_first();
    let [unit] = units.as_slice() else {
        panic!("{units:?}");
    };
    assert_eq!(unit.total_ms, 120.0);
    assert_eq!(unit.kinds[0].ms, 120.0);
    assert_eq!(unit.steps.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_unit_within_the_threshold_is_not_kept() {
    let record = SlowRecord::default();
    record
        .timed(Unit::pass("quick_pass"), &None, sleep(THRESHOLD))
        .await;

    assert_eq!(kept(&record, "quick_pass"), []);
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_keeps_its_connection_counts_only_its_steps() {
    let record = SlowRecord::default();
    let unit = Unit::new(UnitKind::Request, "open_wait").counting(Counted::OwnSteps);
    let work = async {
        sleep(Duration::from_secs(600)).await;
        profile::step(Kind::StoreRun, millis(20), || Source::Named("read"));
    };

    record.timed(unit, &None, work).await;

    assert_eq!(kept(&record, "open_wait"), []);
}

#[test]
fn the_record_keeps_the_newest_units() {
    let record = SlowRecord::default();
    for number in 0..=KEPT {
        let unit = Unit::pass(&number.to_string());
        let tally = Tally::default();
        record.finish(unit, None, THRESHOLD * 2, &tally);
    }

    let units = record.newest_first();
    assert_eq!(units.len(), KEPT);
    assert_eq!(units[0].subject, KEPT.to_string());
    assert_eq!(units[KEPT - 1].subject, "1");
}

#[test]
fn log_lines_are_limited_per_window_and_count_those_dropped() {
    let mut limit = LogLimit::default();
    let start = Instant::now();
    for _ in 0..LOGGED_PER_WINDOW {
        assert_eq!(limit.admit(start), Some(0));
    }

    assert_eq!(limit.admit(start), None);
    assert_eq!(limit.admit(start + millis(1)), None);
    assert_eq!(limit.admit(start + LOG_WINDOW), Some(2));
}

#[test]
fn a_log_line_names_the_unit_its_kinds_and_its_slowest_step() {
    let mut tally = Tally::default();
    tally.add(Kind::GateWait, millis(80), || Source::Named("git"));
    tally.add(Kind::StoreRun, millis(30), || Source::Named("read"));
    let space = Some(SpaceId::from("space"));
    let unit = SlowUnit::new(
        UnitKind::Request,
        "set_progress".into(),
        space,
        millis(123),
        &tally,
    );

    let line = line(&unit, 3);

    assert_eq!(
        line,
        "slow request set_progress 123.0ms for space space: store_run 30.0ms, \
         gate_wait 80.0ms; slowest gate_wait git 80.0ms (3 slow units not logged before it)"
    );
}

fn unit_for(subject: &str, space: Option<&str>, ended: i64) -> SlowUnit {
    SlowUnit {
        ended: UnixTime::from_seconds(ended),
        space: space.map(SpaceId::from),
        ..SlowUnit::new(
            UnitKind::Request,
            subject.into(),
            None,
            THRESHOLD,
            &Tally::default(),
        )
    }
}

#[test]
fn a_scoped_reader_reads_its_scopes_units_and_those_for_no_space() {
    let record = SlowRecord::default();
    record.keep(unit_for("mine", Some("mine"), 1));
    record.keep(unit_for("other", Some("other"), 2));
    record.keep(unit_for("daemon", None, 3));

    let read = record.read(None, |space| space.as_str() == "mine");

    let subjects: Vec<_> = read.iter().map(|unit| unit.subject.as_str()).collect();
    assert_eq!(subjects, ["daemon", "mine"]);
}

#[test]
fn a_reader_reads_back_only_as_far_as_since() {
    let record = SlowRecord::default();
    for ended in 1..=4 {
        record.keep(unit_for(&ended.to_string(), None, ended));
    }

    let read = record.read(Some(UnixTime::from_seconds(3)), |_| true);

    let subjects: Vec<_> = read.iter().map(|unit| unit.subject.as_str()).collect();
    assert_eq!(subjects, ["4", "3"]);
}

#[tokio::test(start_paused = true)]
async fn a_slow_unit_nothing_attributed_acts_for_its_owner() {
    let record = SlowRecord::default();
    let owner: Owner = Box::pin(async { Some(SpaceId::from("owner")) });
    let unit = Unit::new(UnitKind::Request, "owned").owned_by(owner);

    record.timed(unit, &None, sleep(millis(200))).await;

    let spaces: Vec<_> = kept(&record, "owned")
        .into_iter()
        .map(|unit| unit.space)
        .collect();
    assert_eq!(spaces, [Some(SpaceId::from("owner"))]);
}

#[tokio::test(start_paused = true)]
async fn a_unit_within_the_threshold_never_reads_its_owner() {
    let record = SlowRecord::default();
    let owner: Owner = Box::pin(async { panic!("a quick unit reads no owner") });
    let unit = Unit::new(UnitKind::Request, "quick owned").owned_by(owner);

    record.timed(unit, &None, sleep(THRESHOLD)).await;

    assert_eq!(kept(&record, "quick owned"), []);
}

#[tokio::test(start_paused = true)]
async fn a_unit_attributed_while_it_ran_keeps_that_space_over_its_owner() {
    let record = SlowRecord::default();
    let owner: Owner = Box::pin(async { panic!("an attributed unit reads no owner") });
    let unit = Unit::new(UnitKind::Request, "attributed").owned_by(owner);
    let learned = unit.learned.clone();
    let work = async {
        learned.set(SpaceId::from("named"));
        sleep(millis(200)).await;
    };

    record.timed(unit, &None, work).await;

    let spaces: Vec<_> = kept(&record, "attributed")
        .into_iter()
        .map(|unit| unit.space)
        .collect();
    assert_eq!(spaces, [Some(SpaceId::from("named"))]);
}
