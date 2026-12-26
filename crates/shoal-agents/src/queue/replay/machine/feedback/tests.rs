use shoal_curves::{Cpu, FifoUse, READ_STEP, Reading, Recording};
use shoal_daemon_base::run_usage::RunUsage;
use shoal_protocol::runs::CommandKey;

use super::*;

fn key() -> RunKey {
    RunKey::Command(CommandKey::Named("test".into()))
}

/// The history of one run that held `memory` in each step, idle throughout,
/// where nothing read a step without any.
fn after(memory: &[Option<u64>]) -> RunHistory {
    let mut recording = Recording::new(READ_STEP);
    for (step, memory) in (0..).zip(memory) {
        let Some(memory) = *memory else {
            continue;
        };
        recording.record(Reading {
            at: READ_STEP * step,
            memory,
            cpu: Some(Cpu::Cores(0.0)),
            concurrency: None,
            programs: Default::default(),
            fifo: FifoUse::Unknown,
        });
    }
    let mut history = RunHistory::default();
    history.record(
        &key(),
        &RunUsage {
            ended_at: UnixTime::EPOCH,
            peak_memory: memory.iter().flatten().copied().max().unwrap_or(0),
            duration: READ_STEP * memory.len() as u32,
            whole: true,
            oom_killed: false,
            estimate: None,
            pauses: Vec::new(),
            stop: None,
            curve: recording.curve(),
            after_stop: false,
            failed: false,
            shortfall: None,
            request: None,
            lesson: None,
            arguments: None,
        },
    );
    history
}

fn all(coverage: Coverage) -> Coverage {
    assert_eq!(coverage, Coverage::default());
    coverage
}

#[test]
fn a_step_nothing_read_keeps_its_time() {
    let runs = after(&[Some(1), Some(1), None, None, Some(9)]);

    let of = OfKey::of(&runs, &key(), READ_STEP * 2);

    let full = Coverage::default();
    assert_eq!(of.growths.from_start(full), Some(1));
    assert_eq!(of.growths.len(), 5);
    // The first reading shows no CPU use yet.
    assert_eq!(of.longest_idle, Some(READ_STEP));
}

#[test]
fn a_build_whose_key_has_no_run_counts_at_all_the_growth_of_the_others() {
    let repository: RepositoryId = "repo".into();
    let runs = after(&[Some(1), Some(1), Some(9)]);
    let history = History(BTreeMap::from([(&repository, &runs)]));
    let run_of = |key| RunOf {
        repository: "repo".into(),
        key,
        arguments: None,
    };
    let mut learned = Learned::default();
    learned.coverage.held_in_calm(1);

    let (_, coverage) = learned.of(&history, Some(&run_of(key())));
    assert_eq!(coverage, learned.coverage);
    assert!(coverage.share() < 1.0);

    let unseen = RunKey::Command(CommandKey::Named("lint".into()));
    let (of, coverage) = learned.of(&history, Some(&run_of(unseen)));
    let grown = |of: &OfKey, coverage| of.growths.from_start(all(coverage));
    assert_eq!(grown(&of, coverage), Some(1));

    // A slower response sees more of the growth.
    learned.responses.record(READ_STEP * 2);
    let (of, coverage) = learned.of(&history, None);
    assert_eq!(grown(&of, coverage), Some(9));
}
