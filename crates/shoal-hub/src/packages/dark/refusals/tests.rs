use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn refusals(at_risk: bool) -> ProvenRefusals {
    ProvenRefusals {
        last_at: at(100),
        at_risk,
    }
}

fn moment(now: UnixTime, listening_since: UnixTime) -> Moment {
    Moment {
        now,
        listening_since,
    }
}

#[test]
fn refusals_at_risk_go_dark_from_the_last_once_silent_long_enough() {
    let silent = at(100) + SILENCE;
    let before = silent - Duration::from_secs(1);
    assert_eq!(refusals(true).dark_at(moment(before, at(0))), None);
    assert_eq!(refusals(true).dark_at(moment(silent, at(0))), Some(at(100)));
    assert_eq!(refusals(false).dark_at(moment(silent, at(0))), None);
}

#[test]
fn silence_counts_from_when_the_hub_began_listening_if_after_the_last_refusal() {
    let started = at(5_000);
    let silent = started + SILENCE;
    let before = silent - Duration::from_secs(1);
    assert_eq!(refusals(true).dark_at(moment(before, started)), None);
    assert_eq!(
        refusals(true).dark_at(moment(silent, started)),
        Some(started)
    );
}

#[test]
fn a_member_refused_stays_at_risk_as_the_hub_last_knew_it() {
    let quiet = StoredMember::new("laptop", at(1));
    let heard =
        |stored: &StoredMember, reported| ProvenRefusals::heard(stored, at(200), reported).at_risk;
    assert!(!heard(&quiet, false));
    assert!(heard(&quiet, true));
    let dark = StoredMember {
        dark_at: Some(at(50)),
        ..quiet.clone()
    };
    assert!(heard(&dark, false));
    let away = |at_risk| StoredMember {
        restart: Some(PlannedRestart::Away {
            since: at(40),
            dropped_at: at(50),
            at_risk,
        }),
        ..quiet.clone()
    };
    assert!(heard(&away(true), false));
    assert!(!heard(&away(false), false));
    let refused = StoredMember {
        refused: Some(refusals(true)),
        ..quiet.clone()
    };
    assert!(heard(&refused, false));
    assert_eq!(
        ProvenRefusals::heard(&refused, at(200), false).last_at,
        at(200)
    );
}
