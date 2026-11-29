use super::*;

#[test]
fn a_pass_over_ended_turns_keeps_an_earlier_held_back_send() {
    let now = Instant::now();
    let (soon, later) = (now + Duration::from_secs(60), now + 5 * AT_RISK_CHECK_EVERY);
    assert_eq!(next_due(Some(soon), None, false), Some(soon));
    assert_eq!(next_due(Some(later), Some(soon), false), Some(soon));
    assert_eq!(next_due(Some(soon), Some(later), false), Some(soon));
    // A pass over every space finds every send held back.
    assert_eq!(next_due(Some(soon), Some(later), true), Some(later));
    assert_eq!(next_due(Some(soon), None, true), None);
}

#[tokio::test]
async fn a_machine_at_risk_looks_at_every_space_each_minute() {
    let (_agents, agents) = watch::channel(0);
    let (_risk, risk) = watch::channel(Causes::default());
    let mut wakes = Wakes::new(agents, risk);
    let start = Instant::now();
    assert!(wakes.every_space(Woke::Tick, false, start));
    let minute = start + AT_RISK_CHECK_EVERY;
    assert!(!wakes.every_space(Woke::Tick, false, minute));
    assert!(wakes.every_space(Woke::Tick, true, minute));
    // Becoming at risk, or a package held back, looks at once; an ended
    // turn looks only at its space.
    assert!(wakes.every_space(Woke::Risk, false, minute));
    assert!(wakes.every_space(Woke::Held, false, minute));
    assert!(!wakes.every_space(Woke::Turn, true, minute));
    assert!(wakes.every_space(Woke::Tick, false, minute + CHECK_EVERY));
}
