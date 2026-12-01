use std::time::Duration;

use tokio::sync::oneshot;

use super::*;

/// Counts the keepalives it sends, listening to the first `listened`.
struct Counting {
    sent: usize,
    listened: usize,
}

impl Keepalive for &mut Counting {
    async fn keepalive(&mut self) -> bool {
        self.sent += 1;
        self.sent <= self.listened
    }
}

#[tokio::test(start_paused = true)]
async fn slow_work_sends_keepalives_until_the_wrapper_stops_listening() {
    let (finish, finished) = oneshot::channel::<()>();
    let mut counting = Counting {
        sent: 0,
        listened: 2,
    };
    let working = keeping_alive(finished, &mut counting);
    let finishing = async {
        tokio::time::sleep(timing::REGISTRATION_KEEPALIVE * 10).await;
        finish.send(()).unwrap();
    };
    let ((_, listening), ()) = tokio::join!(working, finishing);
    assert!(!listening);
    assert_eq!(counting.sent, 3);
}

#[tokio::test(start_paused = true)]
async fn work_that_ends_within_a_keepalive_sends_none() {
    let mut counting = Counting {
        sent: 0,
        listened: usize::MAX,
    };
    let quick = tokio::time::sleep(timing::REGISTRATION_KEEPALIVE - Duration::from_millis(1));
    let (_, listening) = keeping_alive(quick, &mut counting).await;
    assert!(listening);
    assert_eq!(counting.sent, 0);
}
