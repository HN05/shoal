use super::*;

#[test]
fn a_pass_over_ended_turns_keeps_an_earlier_held_back_send() {
    let now = Instant::now();
    let (soon, later) = (now + Duration::from_secs(60), now + 5 * AT_RISK_CHECK_EVERY);
    assert_eq!(next_due(Some(soon), None, false), Some(soon));
    assert_eq!(next_due(Some(later), Some(soon), false), Some(soon));
    assert_eq!(next_due(Some(soon), Some(later), false), Some(soon));
    assert_eq!(next_due(Some(soon), Some(later), true), Some(later));
    assert_eq!(next_due(Some(soon), None, true), None);
}

#[tokio::test]
async fn a_machine_at_risk_looks_at_every_space_each_minute() {
    let (_agents, agents) = watch::channel(0);
    let (_risk, risk) = watch::channel(Causes::default());
    let (_reports, reports) = watch::channel(Taken::default());
    let mut wakes = Wakes::new(agents, risk, reports);
    let start = Instant::now();
    assert!(wakes.every_space(Woke::Tick, false, start));
    let minute = start + AT_RISK_CHECK_EVERY;
    assert!(!wakes.every_space(Woke::Tick, false, minute));
    assert!(wakes.every_space(Woke::Tick, true, minute));
    assert!(wakes.every_space(Woke::Risk, false, minute));
    assert!(wakes.every_space(Woke::Held, false, minute));
    assert!(wakes.every_space(Woke::Listed, false, minute));
    assert!(!wakes.every_space(Woke::Turn, true, minute));
    assert!(wakes.every_space(Woke::Tick, false, minute + CHECK_EVERY));
}

fn held_back(unlisted: &[&SpaceId]) -> HeldBack {
    HeldBack {
        due: None,
        unlisted: unlisted.iter().map(|id| (*id).clone()).collect(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_report_that_lists_a_held_back_space_wakes_a_look_at_every_space() {
    let (_agents, agents) = watch::channel(0);
    let (_risk, risk) = watch::channel(Causes::default());
    let (reports, listings) = watch::channel(Taken::default());
    let mut wakes = Wakes::new(agents, risk, listings);
    let (plan, other) = (
        SpaceId::from("plan".to_owned()),
        SpaceId::from("other".to_owned()),
    );
    assert_eq!(wakes.next().await, Woke::Tick);
    wakes.held_back(held_back(&[&plan]), true);
    wakes.held_back(held_back(&[]), false);
    reports.send_replace(Taken::listing(HashSet::from([other])));
    reports.send_replace(Taken::listing(HashSet::from([plan.clone()])));

    assert_eq!(wakes.next().await, Woke::Listed);
    wakes.held_back(held_back(&[]), true);
    assert_eq!(wakes.next().await, Woke::Tick);
}
