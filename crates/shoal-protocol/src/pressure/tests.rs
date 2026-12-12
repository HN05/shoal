use super::*;

fn percent(value: f64) -> Percent {
    Percent::try_from(value).expect("a finite percent")
}

#[test]
fn a_reading_names_its_signal_whose_memory_its_value_and_its_threshold() {
    let in_use = PressureReading::InUse {
        of: Measured::Machine,
        value: percent(91.25),
        threshold: 90,
    };
    let stall = PressureReading::FullStall {
        of: Measured::Work,
        value: percent(12.0),
        threshold: 10,
    };
    assert_eq!(
        in_use.to_string(),
        "the machine's memory in use at 91.2%, past 90%"
    );
    assert_eq!(
        stall.to_string(),
        "Shoal's work's full memory stall at 12.0%, past 10%"
    );
}

#[test]
fn a_reading_keeps_its_shape_as_json() {
    let reading = PressureReading::InUse {
        of: Measured::Work,
        value: percent(101.5),
        threshold: 100,
    };
    let json = serde_json::to_value(reading).expect("a reading serializes");
    assert_eq!(
        json,
        serde_json::json!({"signal": "in_use", "of": "work", "value": 101.5, "threshold": 100})
    );
    assert_eq!(
        serde_json::from_value::<PressureReading>(json).expect("a reading deserializes"),
        reading
    );
}

#[test]
fn a_percent_is_finite() {
    assert!(Percent::try_from(f64::NAN).is_err());
    assert!(Percent::try_from(f64::INFINITY).is_err());
}
