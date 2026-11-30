use std::time::Duration;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::{Kind, Source, Tally},
    slow_units::UnitKind,
};

use super::*;

#[test]
fn rows_show_the_unit_its_kinds_and_its_slowest_steps() {
    let mut tally = Tally::default();
    tally.add(Kind::StoreRun, Duration::from_millis(80), || {
        Source::Named("src/a.rs:3")
    });
    tally.add(Kind::GateWait, Duration::from_millis(20), || {
        Source::Named("git")
    });
    let space = Some(SpaceId::from("abc"));
    let total = Duration::from_millis(123);
    let unit = SlowUnit::new(
        UnitKind::Request,
        "set_progress".into(),
        space,
        total,
        &tally,
    );

    let rows = rows(&unit, "12:00:00");

    assert_eq!(
        rows,
        [
            "12:00:00 request set_progress 123.0ms space abc",
            "  store_run 80.0ms, gate_wait 20.0ms",
            "  - store_run src/a.rs:3 80.0ms",
            "  - gate_wait git 20.0ms",
        ]
    );
}

#[test]
fn rows_of_a_unit_without_steps_or_space_are_its_heading() {
    let total = Duration::from_millis(150);
    let unit = SlowUnit::new(
        UnitKind::Pass,
        "cleanup".into(),
        None,
        total,
        &Tally::default(),
    );

    assert_eq!(rows(&unit, "12:00:00"), ["12:00:00 pass cleanup 150.0ms"]);
}
