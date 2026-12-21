use shoal_protocol::keep_awake::KeepAwake::{Always, Finish, Handover, Off, Work as Working};

use super::*;

fn presence(away: bool, handing_over: bool, handed_over: bool) -> Presence {
    Presence {
        away,
        handing_over,
        handed_over,
    }
}

#[test]
fn handover_holds_the_lid_until_a_hand_over_finished() {
    let lid = match LID_LOCK {
        true => Wants::LidUntilHandedOver,
        false => Wants::Lock(Lock::None),
    };
    for away in [false, true] {
        let here = presence(away, false, false);
        assert_eq!(wants(Handover, here), lid, "{here:?}");
    }
    let handing = presence(true, true, false);
    assert_eq!(wants(Handover, handing), Wants::Lock(Lock::Full));
    let handed = presence(true, false, true);
    assert_eq!(wants(Handover, handed), Wants::Lock(Lock::None));
}

#[test]
fn off_holds_nothing_whatever_the_presence() {
    let handing = presence(true, true, false);
    assert_eq!(wants(Off, handing), Wants::Lock(Lock::None));
}

#[test]
fn finish_and_work_hold_for_the_work_of_agents() {
    let here = presence(false, false, false);
    let away = presence(true, false, false);
    let watches = Wants::Work(Work::TurnsAndWatches);
    assert_eq!(wants(Finish, here), watches);
    assert_eq!(wants(Finish, away), Wants::Work(Work::Turns));
    assert_eq!(wants(Working, away), watches);
}

#[test]
fn always_holds_the_full_lock_whatever_the_presence() {
    for (away, handing_over, handed_over) in [(false, false, false), (true, false, true)] {
        let presence = presence(away, handing_over, handed_over);
        assert_eq!(wants(Always, presence), Wants::Lock(Lock::Full));
    }
}
