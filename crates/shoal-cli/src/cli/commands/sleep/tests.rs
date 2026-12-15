use std::time::Duration;

use super::*;

fn args(after: Option<&str>, until: Option<&str>) -> SleepTimerArgs {
    SleepTimerArgs {
        after: after.map(|after| after.parse().unwrap()),
        until: until.map(|until| until.parse().unwrap()),
    }
}

#[test]
fn a_timer_fires_after_its_length_or_at_the_next_clock_time() {
    let now = UnixTime::from_seconds(1_795_000_000);
    let message = ["Check".to_owned(), "CI".to_owned()];
    let after = timer(&args(Some("1h30m"), None), &message, now).unwrap();
    assert_eq!(after.at, now + Duration::from_secs(90 * 60));
    assert_eq!(after.message.as_deref(), Some("Check CI"));
    let until = timer(&args(None, Some("14:30")), &[], now).unwrap();
    let clock: shoal_core::triggers::timer::ClockTime = "14:30".parse().unwrap();
    assert_eq!(until.at, clock.next_local(now));
    assert_eq!(until.message, None);
    assert_eq!(timer(&args(None, None), &[], now), None);
}

#[test]
fn sleep_modes_exclude_each_other_and_only_manual_accepts_interrupt() {
    use clap::{Args, Command, FromArgMatches};
    let parse = |flags: &[&str]| {
        let matches = SleepArgs::augment_args(Command::new("sleep"))
            .try_get_matches_from(std::iter::once("sleep").chain(flags.iter().copied()))?;
        SleepArgs::from_arg_matches(&matches)
    };
    assert_eq!(mode(&parse(&[]).unwrap()), Some(Sleep::Turn));
    assert_eq!(
        mode(&parse(&["--after-each-turn"]).unwrap()),
        Some(Sleep::Permanent)
    );
    let manual = parse(&["s12", "--manual", "--interrupt"]).unwrap();
    assert_eq!(mode(&manual), Some(Sleep::Manual));
    assert!(manual.interrupt);
    assert_eq!(mode(&parse(&["--undo"]).unwrap()), None);
    for flags in [
        &["--permanent"][..],
        &["--interrupt"],
        &["--manual", "--after-each-turn"],
        &["--manual", "--undo"],
        &["--undo", "--for", "20m"],
    ] {
        assert!(parse(flags).is_err(), "{flags:?}");
    }
}

#[test]
fn manual_sleep_summary_targets_the_selected_space() {
    let slept = Slept {
        space: "review".parse().unwrap(),
        number: shoal_ids::space_ids::SpaceNumber::new(12),
        sleep: Some(Sleep::Manual),
        wake_at: None,
        idle_wake_minutes: None,
    };
    let text = summary(&slept);
    assert!(text.contains("shoal sleep s12 --undo"), "{text}");
}
