use super::*;

const SINCE: UnixTime = UnixTime::from_seconds(1_800_000_000);

#[test]
fn the_picker_marks_the_level_in_effect_and_the_configs() {
    let until = UnixTime::from_seconds(1_800_003_600);
    let state = KeepAwakeState {
        configured: KeepAwake::Finish,
        caffeine: Some(Caffeine {
            since: SINCE,
            level: KeepAwake::Work,
            ends: CaffeineEnd::At(until),
        }),
    };
    let work = level_label(KeepAwake::Work, &state);
    assert!(work.contains("in effect"), "{work}");
    assert!(work.contains(&until.local_minutes()), "{work}");
    let finish = level_label(KeepAwake::Finish, &state);
    assert!(finish.ends_with("(keep_awake)"), "{finish}");
    let off = level_label(KeepAwake::Off, &state);
    assert!(!off.contains('('), "{off}");
    let configured = KeepAwakeState {
        caffeine: None,
        ..state
    };
    let finish = level_label(KeepAwake::Finish, &configured);
    assert!(finish.ends_with("(in effect, keep_awake)"), "{finish}");
}

#[test]
fn a_caffeine_without_a_time_ends_at_the_next_wake() {
    let caffeine = Caffeine {
        since: SINCE,
        level: KeepAwake::Off,
        ends: CaffeineEnd::NextWake,
    };
    let message = caffeinated_message(&caffeine, Some("laptop"));
    assert!(message.contains("machine laptop"), "{message}");
    assert!(message.contains("off until it next wakes"), "{message}");
}
