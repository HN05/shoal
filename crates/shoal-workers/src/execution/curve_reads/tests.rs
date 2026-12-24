use super::*;

const GIB: u64 = 1 << 30;

fn reports(peaks: &Arc<ReadPeaks>) -> ReadReports {
    ReadReports {
        cpu_time: watch::channel(None).0,
        peaks: peaks.clone(),
    }
}

#[test]
fn reads_note_the_most_memory_since_the_previous_report() {
    let peaks = Arc::default();
    let mut reads = CurveReads::following(
        Concurrent::default(),
        Some(reports(&peaks)),
        SharedRecording::default(),
    );
    let mut read = |second: u64, memory: u64| {
        reads.read(Duration::from_secs(second), memory, None, Programs::new());
    };
    read(1, GIB);
    read(2, 8 * GIB);
    read(3, GIB);
    assert_eq!(peaks.take(), (8 * GIB, None), "no concurrency");
}

#[test]
fn reads_note_the_jobs_the_command_took_at_start() {
    let peaks = Arc::default();
    let concurrent = Concurrent::new(None, Some(8));
    let mut reads = CurveReads::following(
        concurrent,
        Some(reports(&peaks)),
        SharedRecording::default(),
    );
    reads.read(Duration::from_secs(1), GIB, None, Programs::new());
    assert_eq!(peaks.take(), (GIB, Some(8)));
}

#[test]
fn a_report_takes_the_most_jobs_since_the_previous_one_and_starts_over() {
    let peaks = ReadPeaks::default();
    peaks.note(8 * GIB, Some(8));
    peaks.note(GIB, Some(1));
    assert_eq!(peaks.take(), (8 * GIB, Some(8)));
    peaks.note(GIB, Some(1));
    assert_eq!(peaks.take(), (GIB, Some(1)));
    assert_eq!(peaks.take(), (0, None));
}
