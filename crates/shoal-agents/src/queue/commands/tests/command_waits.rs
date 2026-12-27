//! #5534 through the queue: a command blocked on a lock its paused holder
//! holds gives the holder its memory, so both finish without help.
use std::time::Instant;

use shoal_core::{process::load::Memory, test_support::stalls::guard};
use shoal_schedule::dependencies::{Run, cases};

use super::*;
use crate::queue::state::AdmittedCommand;

/// The host's memory once `room` is left below its warning level.
fn room(fixture: &Fixture, room: u64) -> Memory {
    let total = 32 * GIB;
    let warning = fixture
        .agents
        .config
        .current()
        .machine
        .overload
        .warning
        .memory_used_percent;
    let below_warning = total / 100 * u64::from(warning);
    Memory {
        total,
        available: total - (below_warning - room),
    }
}

fn named(command: &str) -> CommandKey {
    CommandKey::Named(command.into())
}

/// Run `command` in `workspace` twice at `peak`, so the next run admits
/// at that estimate.
async fn estimate(fixture: &Fixture, workspace: &Workspace, command: &str, peak: u64) {
    for report in ["first", "second"] {
        let mut wrapper = admit_command_key(fixture, workspace, named(command), false).await;
        assert!(matches!(
            wrapper.frame().await,
            AdmissionFrame::Admitted { .. }
        ));
        wrapper.end(reported_run(report, peak)).await;
    }
}

/// `wrapper`'s next frame other than a grant of tokens or a wait.
async fn next_frame(wrapper: &mut Wrapper, awaited: &str) -> AdmissionFrame {
    guard(awaited, async {
        loop {
            match wrapper.frame().await {
                AdmissionFrame::Grant { .. } | AdmissionFrame::Waiting { .. } => {}
                frame => break frame,
            }
        }
    })
    .await
}

async fn report(wrapper: &mut Wrapper, report: RunReport) {
    protocol::write(&mut wrapper.writer, &report).await.unwrap();
}

fn using(memory: u64) -> RunReport {
    RunReport::Using {
        memory: ByteCount(memory),
        swapped: ByteCount(0),
        cached: ByteCount(0),
        cpu_ms: None,
        user_ms: None,
        peak: ByteCount(memory),
        jobs: None,
    }
}

/// The admitted run of `command`.
fn admitted(fixture: &Fixture, command: &str) -> Option<AdmittedCommand> {
    let label = format!("shoal run {command}");
    (fixture.agents.agent_queue.admitted_commands().into_iter()).find(|run| run.label == label)
}

/// Wait until `count` paused commands wait to resume, once their
/// wrappers reported their reclaim.
async fn resumes_wait(fixture: &Fixture, count: usize) {
    let queue = &fixture.agents.agent_queue;
    guard(format!("{count} resumes to wait"), async {
        while queue.waiting_oneshots().len() < count {
            tokio::task::yield_now().await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_paused_holder_resumes_for_the_command_blocked_on_it_and_both_finish() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    estimate(&fixture, &workspace, "doctest", 6 * GIB).await;
    estimate(&fixture, &workspace, "lint", 6 * GIB).await;
    let host = &fixture.agents.host;
    host.set_pause_room(16 * GIB);

    // Doctest takes the build directory lock, and higher-ranked work
    // pauses it.
    let mut doctest = admit_command_key(&fixture, &workspace, named("doctest"), false).await;
    assert!(matches!(
        next_frame(&mut doctest, "doctest's admission").await,
        AdmissionFrame::Admitted { .. }
    ));
    report(&mut doctest, using(6 * GIB)).await;
    let queue = &fixture.agents.agent_queue;
    let doctest_id = admitted(&fixture, "doctest").unwrap().id;
    assert!(queue.pause_measured(&doctest_id, "higher-ranked work"));
    assert!(matches!(
        next_frame(&mut doctest, "doctest's pause").await,
        AdmissionFrame::Pause { .. }
    ));
    // Lint starts while doctest's pause pushes it to swap, before its
    // resume may wait, and blocks on the lock.
    host.set_memory(room(&fixture, 14 * GIB));
    let mut lint = admit_command_key(&fixture, &workspace, named("lint"), false).await;
    assert!(matches!(
        next_frame(&mut lint, "lint's admission").await,
        AdmissionFrame::Admitted { .. }
    ));
    report(&mut lint, using(GIB)).await;
    let reclaimed = RunReport::Reclaimed {
        memory: ByteCount(GIB),
        swapped: ByteCount(5 * GIB),
    };
    report(&mut doctest, reclaimed).await;
    resumes_wait(&fixture, 1).await;
    // Lint, which only just started, keeps what doctest's resume needs.
    host.set_memory(room(&fixture, 7 * GIB));
    let lint_id = admitted(&fixture, "lint").unwrap().id;
    crate::queue::tests::dispatch(&fixture).await;
    assert_eq!(admitted(&fixture, "doctest").unwrap().run, Run::Paused);

    // The lock table shows the wait.
    let blocked = cases::look(
        &[cases::sighting(
            lint_id.as_str(),
            doctest_id.as_str(),
            cases::build_lock(),
        )],
        &[],
        &[],
    );
    queue.take_command_look(&blocked, Instant::now());
    // Lint gives way, and once its pause freed its memory doctest resumes
    // in it.
    crate::queue::tests::dispatch(&fixture).await;
    assert!(matches!(
        next_frame(&mut lint, "lint's pause").await,
        AdmissionFrame::Pause { .. }
    ));
    let reclaimed = RunReport::Reclaimed {
        memory: ByteCount(0),
        swapped: ByteCount(GIB),
    };
    report(&mut lint, reclaimed).await;
    resumes_wait(&fixture, 2).await;
    host.set_memory(room(&fixture, 8 * GIB));
    crate::queue::tests::dispatch(&fixture).await;
    assert!(matches!(
        next_frame(&mut doctest, "doctest's resume").await,
        AdmissionFrame::Resume
    ));

    // Doctest finishes and releases the lock, and lint resumes and
    // finishes.
    doctest.end(reported_run("third", 6 * GIB)).await;
    queue.take_command_look(&cases::look(&[], &[], &[]), Instant::now());
    host.set_memory(room(&fixture, 16 * GIB));
    crate::queue::tests::dispatch(&fixture).await;
    assert!(matches!(
        next_frame(&mut lint, "lint's resume").await,
        AdmissionFrame::Resume
    ));
    lint.end(reported_run("third", 6 * GIB)).await;
    assert!(queue.admitted_commands().is_empty());
}
