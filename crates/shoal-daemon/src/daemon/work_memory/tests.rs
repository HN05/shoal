use super::*;
use crate::config::memory_limit::MemoryLimitSetting;

#[test]
fn unread_containers_warn_once_each_time_they_begin_to_hold_back_work() {
    let mut unread = UnreadContainers::default();
    assert!(!unread.begins(false));
    assert!(unread.begins(true));
    // While they go on holding work back, nothing more.
    assert!(!unread.begins(true));
    // Read again, or no longer holding back, then holding back once more.
    assert!(!unread.begins(false));
    assert!(unread.begins(true));
}

#[test]
fn unread_work_holds_back_starts_only_under_a_limit_protection_reads() {
    let mut config = Config::default();
    config.machine.memory_limit = MemoryLimitSetting::Off;
    assert!(!unread_work_holds(&config));
    config.machine.memory_limit = MemoryLimitSetting::Limit(MemoryLimit::Bytes(8 << 30));
    assert!(unread_work_holds(&config));
    config.machine.overload.memory.enabled = false;
    assert!(!unread_work_holds(&config));
}

#[test]
fn status_names_a_slice_cap_only_where_it_differs_from_the_limit() {
    assert_eq!(differing(Some(8192), 8192, 4096), None);
    assert_eq!(differing(None, u64::MAX, 4096), None);
    // The kernel keeps a limit off a page boundary as the page below it.
    assert_eq!(differing(Some(8200), 8192, 4096), None);
    let lower = Some(SliceMemoryCap { bytes: Some(4096) });
    assert_eq!(differing(Some(8192), 4096, 4096), lower);
    assert_eq!(differing(None, 4096, 4096), lower);
    let uncapped = Some(SliceMemoryCap { bytes: None });
    assert_eq!(differing(Some(8192), u64::MAX, 4096), uncapped);
}
