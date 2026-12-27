//! What a command reports of its pause, and when it ends after a stop, reaches
//! what the machine measured of its own actions.
use std::time::{Duration, Instant};

use shoal_core::test_support::stalls::guard;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::{
    headroom::{Headroom, Room},
    pressure::{Assessment, Evidence, Pressure, Shortage},
    relief::Action,
};

use super::*;
use crate::{
    memory_pressure::Sampled,
    queue::commands::{RamFreed, pause_line},
};

/// Have memory judged short, without which nothing is measured.
fn run_short(fixture: &Fixture) {
    let at = Instant::now();
    let judged = Assessment {
        at,
        host: Shortage::Short(Evidence::InUse),
        work: None,
        pressure: Pressure::Calm,
    };
    let headroom = Headroom {
        at,
        host: Room::Bytes(0),
        work: Room::Unlimited,
    };
    (fixture.agents.memory_judged).publish(Some(Sampled {
        judged,
        headroom,
        overlap: None,
    }));
}

/// Admit a command and wait until it is counted at `memory`.
async fn running(fixture: &Fixture, workspace: &Workspace, memory: u64) -> (Wrapper, QueueEntryId) {
    let mut wrapper = admit(fixture, workspace, true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let using = RunReport::Using {
        memory: ByteCount(memory),
        swapped: ByteCount(0),
        cached: ByteCount(0),
        cpu_ms: None,
        user_ms: None,
        peak: ByteCount(memory),
        jobs: None,
    };
    protocol::write(&mut wrapper.writer, &using).await.unwrap();
    let queue = &fixture.agents.agent_queue;
    let id = guard("the command's usage", async {
        loop {
            let counted = (queue.running_measured().into_iter()).find(|run| run.using == memory);
            if let Some(run) = counted {
                break run.id;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    (wrapper, id)
}

/// The next frame that is no grant of tokens.
async fn asked(wrapper: &mut Wrapper) -> AdmissionFrame {
    loop {
        match wrapper.frame().await {
            AdmissionFrame::Grant { .. } => {}
            frame => break frame,
        }
    }
}

fn frees(fixture: &Fixture, action: Action, within: Duration) -> Option<u64> {
    run_short(fixture);
    fixture.agents.frees_within(action, GIB, within)
}

fn ram(held: u64, freed: u64, took_ms: u64) -> RamFreed {
    RamFreed {
        held: ByteCount(held),
        swapped: ByteCount(2 * GIB),
        freed: ByteCount(freed),
        took_ms,
    }
}

#[test]
fn a_pause_is_logged_with_the_verdict_its_ram_alone_would_change() {
    let id = QueueEntryId::from("oneshot:5");
    let freed_nothing = pause_line(&id, (4 * GIB, 2 * GIB), ram(2 * GIB, 0, 900));
    assert_eq!(
        freed_nothing,
        "pause of oneshot:5 freed 0 of 2048 MiB in RAM, beside 2048 MiB already out of it, \
         in 900ms: enough, but too little by RAM alone"
    );
    let freed_all = pause_line(&id, (4 * GIB, 4 * GIB), ram(2 * GIB, 2 * GIB, 900));
    assert!(freed_all.ends_with("in 900ms: enough"), "{freed_all}");
}

/// Pause a command that holds 4 GiB and have it report `came_to` before it
/// ends as `ran`.
async fn pause(fixture: &Fixture, workspace: &Workspace, came_to: RunReport, ran: &str) {
    let (mut wrapper, id) = running(fixture, workspace, 4 * GIB).await;
    run_short(fixture);
    assert!(fixture.agents.agent_queue.pause_measured(&id, "a build"));
    assert!(matches!(
        asked(&mut wrapper).await,
        AdmissionFrame::Pause { .. }
    ));
    protocol::write(&mut wrapper.writer, &came_to)
        .await
        .unwrap();
    wrapper.end(reported_run(ran, 4 * GIB)).await;
}

#[tokio::test]
async fn three_pauses_predict_the_next_by_the_share_and_time_they_reported() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let minute = Duration::from_secs(60);
    for report in ["first", "second", "third"] {
        assert_eq!(frees(&fixture, Action::Pause, minute), None);
        let freed = RunReport::PauseFreed {
            held: ByteCount(6 * GIB),
            freed: ByteCount(4 * GIB),
            ram: Some(ram(4 * GIB, 2 * GIB, 8000)),
        };
        pause(&fixture, &workspace, freed, report).await;
    }
    assert_eq!(frees(&fixture, Action::Pause, minute), Some(GIB / 2));
    let second = Duration::from_secs(1);
    assert_eq!(frees(&fixture, Action::Pause, second), Some(GIB / 4));
    assert_eq!(frees(&fixture, Action::Stop, minute), None);
    // A pause that a stop cut short was slower, but may have freed more.
    let cut = RunReport::PauseCut {
        ram: ram(4 * GIB, GIB, 16_000),
    };
    pause(&fixture, &workspace, cut, "fourth").await;
    assert_eq!(frees(&fixture, Action::Pause, second), Some(GIB / 16));
    assert_eq!(frees(&fixture, Action::Pause, minute), Some(GIB / 2));
}

#[tokio::test]
async fn three_stops_predict_that_the_next_frees_what_its_command_holds() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let hour = Duration::from_secs(3600);
    for _ in 0..3 {
        assert_eq!(frees(&fixture, Action::Stop, hour), None);
        let (mut wrapper, id) = running(&fixture, &workspace, 4 * GIB).await;
        let stop = CommandStop::Protection {
            reading: shoal_protocol::test_support::pressure::IN_USE,
        };
        run_short(&fixture);
        let queue = &fixture.agents.agent_queue;
        assert!(queue.stop_measured(&id, stop, "memory pressure"));
        assert!(matches!(
            asked(&mut wrapper).await,
            AdmissionFrame::Stop { .. }
        ));
        wrapper.end(stopped_run(4 * GIB)).await;
    }
    assert_eq!(frees(&fixture, Action::Stop, hour), Some(GIB));
}
