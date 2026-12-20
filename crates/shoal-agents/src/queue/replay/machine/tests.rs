use shoal_protocol::{priority::Priority, rank::Tier};
use shoal_schedule::ranking::Ranking;

use super::*;
use crate::queue::replay::{Estimates, STEP};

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
        cpu: None,
        runs_for: Some(Duration::from_secs(600)),
        started_at: UnixTime::EPOCH,
        pooled: false,
    };
    Work {
        arrival,
        state,
        started: true,
        ran: Duration::ZERO,
        estimate: JobCost::counted_at(8 * GIB).estimate,
        may_use: None,
        after_stop: false,
        claim: None,
        pooled: false,
    }
}

fn whole(work: &Work) -> Option<u64> {
    match work.weighed() {
        limits::Work::Measured { footprint, .. } => footprint.map(|footprint| footprint.whole),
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

/// A machine whose work may use 16 GiB on 8 cores, with no work of its
/// own.
fn idle_machine() -> Machine {
    let memory = Memory {
        work: 16 * GIB,
        critical: 16 * GIB,
    };
    let estimator = Estimator::new(Estimates::Recorded, HashMap::new());
    let memory = (memory, Outside::default());
    let cpu = Cpu {
        cores: 8,
        agent_millicores: 250,
    };
    Machine::new(memory, cpu, Vec::new(), estimator, UnixTime::EPOCH)
}

#[test]
fn a_machine_bids_for_an_offer_admission_picks_and_starts_it_once_won() {
    let mut machine = idle_machine();
    let job = Arrival {
        kind: WaitKind::Job,
        estimate: Some(4 * GIB),
        peak: 4 * GIB,
        pooled: true,
        ..command(State::queued(UnixTime::EPOCH)).arrival
    };
    let id = job.id.clone();
    machine.offer(job, 2);

    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids().get(&id), Some(&Bidding { displaces: false }));
    assert_eq!(machine.take_pooled_events(), Vec::new());

    machine.grant(&id, Some(Duration::from_secs(600)));
    machine.step(&Ranking, STEP);
    assert_eq!(machine.bids(), HashMap::new());
    assert_eq!(
        machine.take_pooled_events(),
        vec![(id, PooledEvent::Started(UnixTime::EPOCH + STEP))]
    );
}
