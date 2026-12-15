use super::*;

#[test]
fn sparse_reserve_waits_for_headroom_then_releases_allocated_blocks() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        ..Reserve::new(root.path())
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
        available: |_| Ok(u64::MAX),
        ..Reserve::new(&manager.paths.state)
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
        ..Reserve::new(root.path())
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
        ..Reserve::new(root.path())
    };
    assert!(reserve.ensure(u64::MAX, 0).unwrap());
    let metadata = reserve.path.metadata().unwrap();
    assert_eq!(metadata.len(), reserve.bytes);
    assert!(metadata.blocks() * 512 >= reserve.bytes, "{metadata:?}");
    assert!(reserve.ensure(0, 0).unwrap());
}

#[test]
fn final_check_rejects_a_released_reserve() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        bytes: 1 << 20,
        ..Reserve::new(root.path())
    };
    let file = File::create_new(&reserve.path).unwrap();
    reserve.write_reserve(&file).unwrap();
    reserve.release().unwrap();
    let error = reserve.sync_and_check(&file).unwrap_err();
    assert!(error.to_string().contains("released"), "{error}");
}
