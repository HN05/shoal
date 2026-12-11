#[test]
fn allocations_come_from_mimalloc() {
    unsafe extern "C" {
        fn mi_is_in_heap_region(pointer: *const core::ffi::c_void) -> bool;
    }
    let allocated = Box::new([0_u8; 4096]);
    let pointer = std::ptr::from_ref(&*allocated).cast();
    let owned = unsafe { mi_is_in_heap_region(pointer) };
    assert!(
        owned,
        "the allocator returned memory that mimalloc does not own"
    );
}
