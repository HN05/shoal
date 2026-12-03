use std::{cell::Cell, ffi::c_void};

use super::Owned;

/// Counts a release in the `Cell<u32>` the object points at.
unsafe extern "C" fn count(object: *const c_void) {
    // SAFETY: the test's object points at its counter.
    let releases = unsafe { &*object.cast::<Cell<u32>>() };
    releases.set(releases.get() + 1);
}

/// Fails a test that releases null, which crashes `CFRelease`.
unsafe extern "C" fn refuse(_: *const c_void) {
    panic!("released a null object");
}

#[test]
fn null_is_owned_by_nobody_and_never_released() {
    // SAFETY: null is no object to release.
    let owned = unsafe { Owned::new(std::ptr::null(), refuse) };
    assert!(owned.is_none());
}

#[test]
fn an_owned_object_is_released_once_when_dropped() {
    let releases = Cell::new(0_u32);
    // SAFETY: `count` stands for the release, and the counter outlives
    // the wrapper.
    let owned = unsafe { Owned::new((&raw const releases).cast(), count) };
    let owned = owned.expect("a non-null object is owned");
    assert_eq!(owned.get(), (&raw const releases).cast());
    assert_eq!(releases.get(), 0);
    drop(owned);
    assert_eq!(releases.get(), 1);
}
