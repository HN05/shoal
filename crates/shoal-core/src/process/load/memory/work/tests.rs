use super::*;

#[test]
fn work_reads_against_its_limit() {
    let work = WorkLimit {
        limit: 1000,
        sampled: None,
    };
    let memory = work.against(400);
    assert_eq!((memory.total, memory.available), (1000, 600));
    assert!(memory.used_at_least(40) && !memory.used_at_least(41));
    assert_eq!(work.against(1200).available, 0);
}

#[test]
fn work_outside_the_slice_counts_beside_it() {
    let work = WorkLimit {
        limit: 1000,
        sampled: Some(SampledWork {
            all: 700,
            outside_slice: 300,
        }),
    };
    // Of the slice's 600, 400 is neither swap nor page cache.
    let slice = Slice {
        used: 600,
        uncached: 400,
        stall: None,
        throttled_above: u64::MAX,
        flow: None,
    };
    let used = work.used(Some(slice)).unwrap().0;
    // Work outside the slice counts as the machine's.
    assert_eq!((used.working_set, used.in_use), (900, Some(400)));
    let used = work.used(None).unwrap().0;
    // Summed samples count a shared page once per process, so they tell
    // nothing of the work's RAM.
    assert_eq!((used.working_set, used.in_use), (700, None));
    let unsampled = WorkLimit {
        sampled: None,
        ..work
    };
    assert!(unsampled.used(Some(slice)).is_err());
    assert!(unsampled.used(None).is_err());
}

#[test]
fn work_reads_against_the_slices_throttle_where_it_is_lower() {
    let work = WorkLimit {
        limit: 1000,
        sampled: None,
    };
    let slice = |throttled_above| Slice {
        used: 0,
        uncached: 0,
        stall: None,
        throttled_above,
        flow: None,
    };
    assert_eq!(work.within(Some(slice(600))).limit, 600);
    assert_eq!(work.within(Some(slice(1500))).limit, 1000);
    assert_eq!(work.within(Some(slice(u64::MAX))).limit, 1000);
    assert_eq!(work.within(None).limit, 1000);
}

#[test]
fn work_outside_the_slice_counts_in_all_and_outside_it() {
    let sampled = SampledWork {
        all: 10,
        outside_slice: 2,
    };
    assert_eq!(
        sampled.with_outside(5),
        SampledWork {
            all: 15,
            outside_slice: 7,
        }
    );
}

#[test]
fn only_a_slice_capped_at_the_limit_with_all_the_work_throttles_it() {
    let work = |outside_slice| WorkLimit {
        limit: 1000,
        sampled: Some(SampledWork {
            all: 500,
            outside_slice,
        }),
    };
    let slice = |throttled_above| Slice {
        used: 500,
        uncached: 400,
        stall: None,
        throttled_above,
        flow: None,
    };
    assert!(work(0).throttled(Some(slice(1000))));
    assert!(work(0).throttled(Some(slice(600))));
    assert!(!work(0).throttled(Some(slice(1500))));
    assert!(!work(0).throttled(Some(slice(u64::MAX))));
    assert!(!work(0).throttled(None));
    assert!(!work(100).throttled(Some(slice(1000))));
}
