use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// A reserve without preallocation whose block count reads `reported`.
fn lagging(root: &Path, reported: &Arc<AtomicU64>) -> Reserve {
    let reported = reported.clone();
    Reserve {
        bytes: 1 << 20,
        preallocate: |_, _| Err(Errno::OPNOTSUPP),
        allocated_bytes: Arc::new(move |_| reported.load(Ordering::SeqCst)),
        ..Reserve::new(root, HostReadings::fixed())
    }
}

#[test]
fn sparse_reserve_waits_for_headroom_then_releases_allocated_blocks() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        allocated_bytes: Arc::new(counted_bytes),
        ..Reserve::new(root.path(), HostReadings::fixed())
    };
    File::create(&reserve.path)
        .unwrap()
        .set_len(reserve.bytes)
        .unwrap();
    let cleanup = 5 << 30;
    assert!(!reserve.ensure(cleanup + reserve.bytes, cleanup).unwrap());
    assert!(!reserve.path.exists());
    assert!(
        reserve
            .ensure(cleanup + reserve.bytes + 1, cleanup)
            .unwrap()
    );
    let allocated = reserve.path.metadata().unwrap().blocks() * 512;
    assert!(allocated >= reserve.bytes, "{allocated}");
    assert!(reserve.ensure(cleanup, cleanup).unwrap());
    reserve.release().unwrap();
    reserve.release().unwrap();
    assert!(!reserve.path.exists());
}

#[tokio::test]
async fn unsupported_preallocation_allows_admission_after_a_disk_stop() {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let reserve = Reserve {
        bytes: 1 << 20,
        preallocate: |_, _| Err(Errno::OPNOTSUPP),
        ..Reserve::new(&manager.paths.state, HostReadings::fixed())
    };
    let mut monitor = super::super::Monitor {
        reserve: Some(reserve.clone()),
        ..Default::default()
    };
    let now = tokio::time::Instant::now();
    monitor.check(&manager, now, |_| Ok(0)).await.unwrap();
    assert!(manager.agents.agent_queue().holds_admission());
    monitor
        .check(&manager, now, |_| Ok(u64::MAX))
        .await
        .unwrap();
    assert!(reserve.allocated(&reserve.path.metadata().unwrap()));
    assert!(!manager.agents.agent_queue().holds_admission());
}

#[test]
fn a_full_disk_does_not_trigger_the_write_fallback() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        preallocate: |_, _| Err(Errno::NOSPC),
        ..Reserve::new(root.path(), HostReadings::fixed())
    };
    let error = reserve.ensure(u64::MAX, 0).unwrap_err();
    assert_eq!(Errno::from_io_error(&error), Some(Errno::NOSPC));
    assert!(!reserve.path.exists());
}

#[test]
fn sparse_preallocation_fills_the_reserve_and_reuses_it_without_headroom() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        preallocate: |file, bytes| {
            file.set_len(bytes).unwrap();
            Ok(())
        },
        allocated_bytes: Arc::new(counted_bytes),
        ..Reserve::new(root.path(), HostReadings::fixed())
    };
    assert!(reserve.ensure(u64::MAX, 0).unwrap());
    let metadata = reserve.path.metadata().unwrap();
    assert_eq!(metadata.len(), reserve.bytes);
    assert!(metadata.blocks() * 512 >= reserve.bytes, "{metadata:?}");
    assert!(reserve.ensure(0, 0).unwrap());
}

#[test]
fn a_fixed_host_s_reserve_is_ready_whatever_blocks_the_filesystem_counts() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        preallocate: |file, bytes| {
            file.set_len(bytes).unwrap();
            Ok(())
        },
        ..Reserve::new(root.path(), HostReadings::fixed())
    };
    assert!(reserve.ready(&Disk::default()));
    let metadata = reserve.path.metadata().unwrap();
    assert!(counted_bytes(&metadata) < reserve.bytes, "{metadata:?}");
}

#[test]
fn final_check_rejects_a_released_reserve() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        ..Reserve::new(root.path(), HostReadings::fixed())
    };
    let file = File::create_new(&reserve.path).unwrap();
    reserve.write_reserve(&file).unwrap();
    reserve.release().unwrap();
    let error = Reserve::synced_metadata(&file).unwrap_err();
    assert!(error.to_string().contains("released"), "{error}");
}

#[test]
fn a_written_reserve_is_kept_until_its_block_count_catches_up() {
    let root = tempfile::tempdir().unwrap();
    let reported = Arc::new(AtomicU64::new(512));
    let reserve = lagging(root.path(), &reported);
    assert!(!reserve.ensure(u64::MAX, 0).unwrap());
    let written = File::open(&reserve.path).unwrap();
    reported.store(reserve.bytes / 2, Ordering::SeqCst);
    assert!(!reserve.ensure(0, 0).unwrap());
    reported.store(reserve.bytes, Ordering::SeqCst);
    assert!(reserve.ensure(0, 0).unwrap());
    let metadata = written.metadata().unwrap();
    assert_eq!(metadata.nlink(), 1, "{metadata:?}");
    assert_eq!(metadata.len(), reserve.bytes);
}

#[tokio::test(start_paused = true)]
async fn the_block_count_deadline_runs_from_the_sync_then_the_reserve_is_written_again() {
    let root = tempfile::tempdir().unwrap();
    let reported = Arc::new(AtomicU64::new(512));
    let reserve = lagging(root.path(), &reported);
    assert!(!reserve.ensure(u64::MAX, 0).unwrap());
    tokio::time::advance(BLOCK_COUNT_DEADLINE - Duration::from_secs(1)).await;
    assert!(!reserve.ensure(u64::MAX, 0).unwrap());
    assert!(reserve.path.exists());
    tokio::time::advance(Duration::from_secs(1)).await;
    let error = reserve.ensure(u64::MAX, 0).unwrap_err();
    assert!(error.to_string().contains("did not allocate"), "{error}");
    assert!(!reserve.path.exists());
    assert!(!reserve.ensure(u64::MAX, 0).unwrap());
    reported.store(reserve.bytes, Ordering::SeqCst);
    assert!(reserve.ensure(0, 0).unwrap());
}

#[test]
fn a_sparse_file_replacing_a_pending_reserve_is_released() {
    let root = tempfile::tempdir().unwrap();
    let reported = Arc::new(AtomicU64::new(512));
    let reserve = lagging(root.path(), &reported);
    assert!(!reserve.ensure(u64::MAX, 0).unwrap());
    let _written = File::open(&reserve.path).unwrap();
    reserve.release().unwrap();
    File::create_new(&reserve.path)
        .unwrap()
        .set_len(reserve.bytes)
        .unwrap();
    assert!(!reserve.ensure(0, 0).unwrap());
    assert!(!reserve.path.exists());
}

#[tokio::test]
async fn the_monitor_admits_agents_once_a_lagging_block_count_catches_up() {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let reported = Arc::new(AtomicU64::new(512));
    let reserve = lagging(&manager.paths.state, &reported);
    let mut monitor = super::super::Monitor {
        reserve: Some(reserve.clone()),
        ..Default::default()
    };
    let now = tokio::time::Instant::now();
    monitor.check(&manager, now, |_| Ok(0)).await.unwrap();
    for _ in 0..2 {
        monitor
            .check(&manager, now, |_| Ok(u64::MAX))
            .await
            .unwrap();
        assert!(manager.agents.agent_queue().holds_admission());
    }
    let written = File::open(&reserve.path).unwrap();
    reported.store(reserve.bytes, Ordering::SeqCst);
    monitor
        .check(&manager, now, |_| Ok(u64::MAX))
        .await
        .unwrap();
    assert!(!manager.agents.agent_queue().holds_admission());
    assert_eq!(written.metadata().unwrap().nlink(), 1);
}
