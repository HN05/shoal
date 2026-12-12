use super::*;
use shoal_protocol::{priority::Priority, rank::Tier};

const GIB: u64 = 1 << 30;

/// A command estimated at 8 GiB that peaks at 12 GiB, in `state`.
fn command(state: State) -> Work {
    let arrival = Arrival {
        id: "command".into(),
        kind: WaitKind::Command,
        repository: None,
        space: None,
        priority: Priority::NORMAL,
        tier: Tier::New,
        at: UnixTime::EPOCH,
        light: false,
        run: None,
        estimate: Some(8 * GIB),
        peak: 12 * GIB,
        runs_for: Some(Duration::from_secs(600)),
    };
    Work {
        arrival,
        state,
        started: true,
        estimate: Some(8 * GIB),
        after_stop: false,
    }
}

fn whole(work: &Work) -> Option<u64> {
    match work.weighed() {
        limits::Work::Measured { whole, .. } => whole,
        _ => None,
    }
}

#[test]
fn a_paused_command_weighs_at_least_the_peak_it_holds_beside_outside_memory() {
    let paused = command(State::Waiting {
        since: UnixTime::EPOCH,
        resumes: Some(Resume::Paused(Duration::from_secs(300))),
    });
    assert_eq!(whole(&paused), Some(12 * GIB));
    let waiting = command(State::Waiting {
        since: UnixTime::EPOCH,
        resumes: None,
    });
    assert_eq!(whole(&waiting), Some(8 * GIB));
}
