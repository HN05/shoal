//! The background writer of the queued items' blocker sections, which
//! edits an item at most once an interval and writes its latest sections
//! in the end, as the progress of draft PRs is written.
use std::sync::Arc;

use shoal_daemon_base::slow_record::Unit;
use tokio::time::Instant;

use crate::daemon::Daemon;
use crate::log;
use crate::progress::publish::Schedule;

/// Writes what was queued while the daemon was down first. An item still
/// queued after its write, because the write failed or a change queued it
/// again, is written again an interval later.
pub async fn run(daemon: Arc<dyn Daemon>) {
    let mut schedule = Schedule::default();
    loop {
        let now = Instant::now();
        request_queued(&*daemon, &mut schedule, now).await;
        for item in schedule.take_due(now) {
            let unit = Unit::pass("blocker sections");
            let written = daemon.spaces().write_item_sections(&*daemon, &item);
            if let Err(error) = daemon
                .spaces()
                .slow_record
                .timed(unit, &None, written)
                .await
            {
                log!("blocker sections of {item}: {error:#}");
            }
        }
        request_queued(&*daemon, &mut schedule, Instant::now()).await;
        let next = schedule.next();
        tokio::select! {
            _ = daemon.spaces().publications.sections.notified() => {}
            _ = tokio::time::sleep_until(next.unwrap_or(now)), if next.is_some() => {}
        }
    }
}

/// Schedule each item the store holds queued.
async fn request_queued(daemon: &dyn Daemon, schedule: &mut Schedule<String>, now: Instant) {
    match daemon.spaces().queued_sections().await {
        Ok(items) => (items.into_iter()).for_each(|item| schedule.request(item, now)),
        Err(error) => log!("blocker sections: {error:#}"),
    }
}
