use super::*;
use crate::config::memory_limit::MemoryLimitSetting;
use crate::daemon::test_support::configure;

#[tokio::test]
async fn unread_containers_are_news_once_each_time_they_begin_to_hold_back_work() {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let told = async || {
        let alerts = manager.notifications.list(false, 20).await.unwrap();
        let unread = |text: &str| text.contains("work memory cannot be read");
        alerts.iter().filter(|alert| unread(&alert.message)).count()
    };
    let limit = |limit: &str| format!("[machine]\nmemory_limit = {limit}\n");
    configure(&manager, &limit("\"none\"")).await;
    follow_unread(&manager, Some(Vec::new())).await;
    assert_eq!(told().await, 0);
    configure(&manager, &limit("\"8GiB\"")).await;
    for _ in 0..2 {
        follow_unread(&manager, Some(Vec::new())).await;
    }
    assert_eq!(told().await, 1);
    follow_unread(&manager, None).await;
    follow_unread(&manager, Some(Vec::new())).await;
    assert_eq!(told().await, 2);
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
