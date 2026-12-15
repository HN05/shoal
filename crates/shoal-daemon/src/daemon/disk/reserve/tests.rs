use super::*;

#[test]
fn sparse_reserve_waits_for_headroom_then_releases_allocated_blocks() {
    let root = tempfile::tempdir().unwrap();
    let reserve = Reserve {
        path: root.path().join("reserve"),
        bytes: 1 << 20,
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
