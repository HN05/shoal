use super::*;

#[tokio::test(start_paused = true)]
async fn a_pause_cut_short_counts_what_it_freed_by_its_latest_reading() {
    let mut progress = Progress::begin(8 << 30, 2 << 30);
    progress.read(7 << 30);
    assert_eq!(progress.cut_short(), None, "too early to tell");
    tokio::time::advance(Duration::from_secs(4)).await;
    progress.read(7 << 30);
    tokio::time::advance(Duration::from_secs(1)).await;
    let freed = Freed {
        held: 8 << 30,
        swapped: 2 << 30,
        freed: 1 << 30,
        took: Duration::from_secs(4),
    };
    assert_eq!(progress.cut_short(), Some(freed));
}

#[tokio::test(start_paused = true)]
async fn a_pause_needs_to_free_at_least_half_of_what_the_command_held() {
    let left = |left| {
        let ram = Progress::begin(8 << 30, 0).freed(left);
        Settled::of(8 << 30, left, ram).is_enough()
    };
    assert!(left(1 << 30));
    assert!(left(4 << 30));
    assert!(!left(5 << 30), "locked pages or full swap");
}
