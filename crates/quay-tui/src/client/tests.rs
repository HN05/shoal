use std::time::Duration;

use tokio::time::Instant;

use super::{FRAME, frames};

#[tokio::test(start_paused = true)]
async fn the_ticks_missed_while_nothing_moved_do_not_come_at_once() {
    let mut frames = frames();
    frames.tick().await;
    tokio::time::advance(Duration::from_secs(3600)).await;
    frames.tick().await;
    let resumed = Instant::now();
    frames.tick().await;
    assert_eq!(resumed.elapsed(), FRAME);
}
