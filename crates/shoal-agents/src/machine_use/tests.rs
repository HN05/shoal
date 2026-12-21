use super::*;
use crate::process::load;
use crate::stand_in::Fixture;

const GIB: u64 = 1 << 30;
const POLL: Duration = Duration::from_secs(10);
const GAP: Duration = Duration::from_secs(30);

fn at(seconds: u64) -> UnixTime {
    UnixTime::EPOCH + Duration::from_secs(seconds)
}

/// CPU ticks after `seconds` of a CPU busy `busy` ticks in every 100.
fn ticks(seconds: u64, busy: u64) -> CpuTicks {
    CpuTicks {
        used: seconds * busy,
        niced: 0,
        total: seconds * 100,
    }
}

fn reading(used: u64) -> MemoryReading {
    MemoryReading {
        memory: load::Memory {
            total: 10 * GIB,
            available: 10 * GIB - used,
        },
        swap: None,
        stall: None,
        swap_ins: None,
        work: None,
        pressure: load::MemoryPressure {
            critical: None,
            stalled: None,
            warning: false,
            safe: true,
        },
        native: None,
    }
}

/// The steps `following` ends as it reads a CPU `busy` and `used` memory
/// every poll from `from` until `until` seconds.
fn follow(
    following: &mut Following,
    (from, until): (u64, u64),
    busy: impl Fn(u64) -> u64,
    used: impl Fn(u64) -> u64,
) -> Vec<Step> {
    let mut cpu = ticks(from, 0);
    (from..=until)
        .step_by(POLL.as_secs() as usize)
        .filter_map(|seconds| {
            if seconds > from {
                let busy = busy(seconds) * POLL.as_secs();
                cpu.used += busy;
                cpu.total += 100 * POLL.as_secs();
            }
            following.observe(at(seconds), Some(cpu), Some(&reading(used(seconds))), GAP)
        })
        .collect()
}

#[test]
fn a_step_ends_on_the_next_five_minute_mark_with_its_cpu_and_memory() {
    let mut following = Following::default();
    // Busy at 80% for the first two minutes, then idle; memory climbs from
    // 2 GiB to 8 GiB at the second minute.
    let busy = |seconds| if seconds <= 120 { 80 } else { 0 };
    let used = |seconds| if seconds <= 120 { 2 * GIB } else { 8 * GIB };
    let steps = follow(&mut following, (0, 2 * STEP.as_secs()), busy, used);
    let first = steps[0];
    assert_eq!(first.at, at(0));
    assert_eq!(first.cpu_busy_percent, Some(32));
    assert_eq!(first.memory_peak_percent, Some(80));
    let mean = first.memory_used_percent.unwrap();
    assert!((50..=60).contains(&mean), "{first:?}");
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[1].at, at(STEP.as_secs()));
}

#[test]
fn a_gap_drops_the_open_step() {
    let mut following = Following::default();
    follow(&mut following, (0, 60), |_| 50, |_| GIB);
    let late = STEP.as_secs() + 60;
    let ended = follow(&mut following, (late, late + 60), |_| 50, |_| GIB);
    assert!(ended.is_empty(), "{ended:?}");
}

#[test]
fn missing_readings_leave_their_share_unknown() {
    let mut following = Following::default();
    let ended: Vec<Step> = (0..=STEP.as_secs())
        .step_by(POLL.as_secs() as usize)
        .filter_map(|seconds| following.observe(at(seconds), None, None, GAP))
        .collect();
    let [step] = ended.as_slice() else {
        panic!("{ended:?}");
    };
    assert_eq!(
        (step.cpu_busy_percent, step.memory_used_percent),
        (None, None)
    );
}

#[tokio::test]
async fn the_store_keeps_a_day_of_steps() -> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let step = |seconds| Step {
        at: at(seconds),
        cpu_busy_percent: Some(10),
        memory_used_percent: Some(20),
        memory_peak_percent: Some(30),
    };
    let day = KEPT.as_secs();
    for seconds in [0, STEP.as_secs(), day] {
        store
            .write(move |tx| {
                record(tx, step(seconds), at(seconds));
                Ok(())
            })
            .await?;
    }
    let kept: Vec<UnixTime> = steps(&store.state()).iter().map(|step| step.at).collect();
    assert_eq!(kept, [at(STEP.as_secs()), at(day)]);
    Ok(())
}
