use super::*;

const GIB: u64 = 1 << 30;

#[test]
fn reads_report_the_most_memory_and_jobs_since_the_previous_report() {
    let reports = ReadReports {
        cpu_time: watch::channel(None).0,
        peak: Arc::new(AtomicU64::new(0)),
        jobs: Arc::new(AtomicU32::new(0)),
    };
    let mut reads = CurveReads::following(Concurrent::default(), Some(reports.clone()));
    let mut read = |second: u64, memory: u64| {
        reads.read(Duration::from_secs(second), memory, None, Programs::new());
    };
    read(1, GIB);
    read(2, 8 * GIB);
    read(3, GIB);
    assert_eq!(reports.peak.swap(0, Ordering::Relaxed), 8 * GIB);
    read(4, 2 * GIB);
    assert_eq!(reports.peak.load(Ordering::Relaxed), 2 * GIB);
    assert_eq!(reports.jobs.load(Ordering::Relaxed), 0, "no concurrency");
}

#[test]
fn reads_report_the_jobs_the_command_took_at_start() {
    let reports = ReadReports {
        cpu_time: watch::channel(None).0,
        peak: Arc::new(AtomicU64::new(0)),
        jobs: Arc::new(AtomicU32::new(0)),
    };
    let concurrent = Concurrent::new(None, Some(8));
    let mut reads = CurveReads::following(concurrent, Some(reports.clone()));
    reads.read(Duration::from_secs(1), GIB, None, Programs::new());
    assert_eq!(reports.jobs.swap(0, Ordering::Relaxed), 8);
}
