use super::*;
use crate::agent_ends::Load;
use crate::time::UnixTime;

fn asleep(cause: EndCause, between_turns: bool, readings: bool) -> Asleep {
    Asleep {
        readings,
        ..Asleep::new(cause, between_turns)
    }
}

/// An agent asleep without OOM kills shows its cause and what that waits
/// for.
#[test]
fn an_asleep_agent_shows_its_cause_and_what_wakes_it() {
    let load = EndCause::Pressure { load: Load::Memory };
    let mid_turn = asleep(load.clone(), false, true);
    assert_eq!(
        (mid_turn.reason(), mid_turn.wakes_when()),
        (
            "critical memory pressure".to_owned(),
            "system load is healthy".to_owned()
        )
    );
    let between = asleep(load, true, true);
    assert_eq!(between.wakes_when(), "an update arrives for it");
}

/// An agent the OOM killer ended shows its kills and that it also waits for
/// memory while recovery is on, after its backoff while that lasts.
#[test]
fn an_asleep_agent_names_its_kills_and_what_it_waits_for() {
    let until = UnixTime::from_seconds(1_000_000);
    let killed = |cause, between_turns, readings, kills, until| Asleep {
        oom_kills: Some(OomBackoff { kills, until }),
        ..asleep(cause, between_turns, readings)
    };
    let between = killed(EndCause::OomKill, true, true, 1, None);
    assert_eq!(between.reason(), "OOM-killed once");
    assert_eq!(
        between.wakes_when(),
        "an update arrives for it and memory recovers"
    );
    let mid_turn = killed(EndCause::OomKill, false, true, 3, Some(until));
    assert_eq!(mid_turn.reason(), "OOM-killed 3 times");
    let after = until.local_minutes();
    assert_eq!(
        mid_turn.wakes_when(),
        format!("memory recovers after {after}")
    );
    // Without recovery's readings, it waits only for its backoff and its stop.
    let unread = killed(EndCause::OomKill, false, false, 3, Some(until));
    assert_eq!(
        unread.wakes_when(),
        format!("the agent queue starts it after {after}")
    );
}
