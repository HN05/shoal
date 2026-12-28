use std::convert::Infallible;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{running_units::UnitWait, slow_units::UnitKind};

use super::{SlowRecord, THRESHOLD, Unit};

/// What the record shows a request that runs `waits` to wait for, once it ran
/// for long after `ready`, beside the pass `removal`, which runs `holds` and
/// starts first.
pub(crate) async fn waits_beside(
    holds: impl Future<Output = Infallible>,
    waits: impl Future<Output = Infallible>,
    ready: impl Future<Output = ()>,
) -> UnitWait {
    let record = SlowRecord::default();
    let space = SpaceId::from("space");
    let request = Unit::new(UnitKind::Request, "convert_agent").acting_for(Some(space.clone()));
    let shown = async {
        ready.await;
        tokio::time::sleep(THRESHOLD * 2).await;
        record.running_for(&space)
    };
    let units = tokio::select! {
        biased;
        never = record.timed(Unit::pass("removal"), &None, holds) => match never {},
        never = record.timed(request, &None, waits) => match never {},
        units = shown => units,
    };
    let [unit] = &units[..] else {
        panic!("one unit acts for the space: {units:?}");
    };
    unit.waits.clone().expect("the request waits")
}
