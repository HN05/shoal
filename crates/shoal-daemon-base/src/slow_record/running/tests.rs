use shoal_protocol::slow_units::UnitKind;
use tokio::time::sleep;

use super::super::SlowRecord;
use super::*;
use crate::slow_record::waits_for;

const LONG: Duration = Duration::from_secs(1);

fn space() -> SpaceId {
    SpaceId::from("space")
}

fn request() -> Unit {
    Unit::new(UnitKind::Request, "convert_agent").acting_for(Some(space()))
}

/// What the record shows for the space after a while in which `work`, a
/// request for it, still runs.
async fn shown_during(
    record: &SlowRecord,
    unit: Unit,
    work: impl Future<Output = ()>,
) -> Vec<RunningUnit> {
    tokio::select! {
        () = record.timed(unit, &None, work) => panic!("the work ended"),
        shown = async { sleep(LONG).await; record.running_for(&space()) } => shown,
    }
}

#[tokio::test(start_paused = true)]
async fn a_unit_shows_a_wait_until_it_ends() {
    let record = SlowRecord::default();
    let removal = || UnitName {
        kind: UnitKind::Pass,
        subject: "removal".into(),
    };
    let shown = async |ends: bool| {
        let work = async {
            let waiting = waits_for("agent_handover", move || vec![removal()]);
            let _waiting = waiting.filter(|_| !ends);
            std::future::pending().await
        };
        let units = shown_during(&record, request(), work).await;
        let [unit] = &units[..] else {
            panic!("one unit acts for the space: {units:?}");
        };
        assert_eq!(unit.unit.subject, "convert_agent");
        unit.waits.as_ref().map(UnitWait::to_string)
    };

    let waits = shown(false).await;
    assert_eq!(
        waits.as_deref(),
        Some("agent_handover, held by pass removal")
    );
    assert_eq!(shown(true).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_unit_and_the_one_that_asks_are_not_listed() {
    let record = SlowRecord::default();
    let endless = record.timed(request(), &None, std::future::pending::<()>());
    assert!(tokio::time::timeout(LONG, endless).await.is_err());
    let asks = record.timed(request(), &None, async {
        sleep(LONG).await;
        record.running_for(&space())
    });
    assert_eq!(asks.await, []);
}

#[tokio::test(start_paused = true)]
async fn a_connection_kept_open_is_listed_only_while_it_waits() {
    let record = SlowRecord::default();
    let shown = async |waits: bool| {
        let unit = request().counting(Counted::OwnSteps);
        let work = async {
            let _waits = waits.then(|| waits_for("agent_handover", Vec::new));
            std::future::pending().await
        };
        shown_during(&record, unit, work).await.len()
    };
    assert_eq!((shown(false).await, shown(true).await), (0, 1));
}
