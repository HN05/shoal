use super::*;

fn incident() -> DiskStatus {
    DiskStatus {
        machine: "fedora".into(),
        path: "/home".into(),
        problem: DiskProblem::LowSpace,
        free_bytes: Some(43 << 20),
        reopen_bytes: 5 << 30,
        cleanup_exhausted: true,
    }
}

#[test]
fn inbox_leads_with_the_action_and_keeps_the_path_on_one_line() {
    let mut disk = incident();
    disk.path = "/tmp/shoal-sandbox-123456789abcdef0/state".into();
    let summary = disk.summary();
    assert_eq!(summary, format!("Free 5.0 GiB on fedora  {}", disk.path));
    assert!(summary.len() + "  disk  ".len() <= 80, "{summary}");
    let report = disk.to_string();
    assert!(report.lines().all(|line| line.len() <= 80), "{report}");
}

#[test]
fn the_requested_space_rounds_up_even_just_above_a_unit_boundary() {
    let mut disk = incident();
    for (missing, expected) in [
        (1, "1 B"),
        ((1 << 10) + 1, "2 KiB"),
        ((1 << 20) + 1, "2 MiB"),
        ((1 << 30) + 1, "1.1 GiB"),
    ] {
        disk.free_bytes = Some(disk.reopen_bytes - missing);
        assert_eq!(disk.shortfall().as_deref(), Some(expected));
    }
    disk.free_bytes = Some(disk.reopen_bytes);
    assert_eq!(disk.shortfall(), None);
}

#[test]
fn an_unknown_reading_does_not_claim_the_disk_is_full() {
    let mut disk = incident();
    disk.free_bytes = None;
    disk.problem = DiskProblem::ReadingUnavailable;
    assert_eq!(disk.summary(), "Disk reading unavailable on fedora  /home");
    let report = disk.to_string();
    assert!(
        report.contains("Recovery requires 5.0 GiB free"),
        "{report}"
    );
    assert!(!report.contains("Cleanup"), "{report}");
}

#[test]
fn a_store_failure_stays_visible_even_when_space_is_low() {
    let mut disk = incident();
    disk.problem = DiskProblem::StoreWriteFailed;
    assert_eq!(disk.summary(), "Store write failed on fedora  /home");
    disk.problem = DiskProblem::ReserveUnavailable;
    assert_eq!(disk.summary(), "Store reserve unavailable on fedora  /home");
    disk.problem = DiskProblem::LowSpace;
    disk.cleanup_exhausted = false;
    assert_eq!(disk.summary(), "Low disk space on fedora  /home");
}
