use super::{Manager, limit, log};
use crate::service::work::memory::{self, Cap};

/// Corrects a cap something else changed, such as another Shoal before this
/// daemon started, or one it could not set.
const CAP_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

pub(in crate::daemon) async fn run(manager: std::sync::Arc<Manager>) {
    if !shoal_core::build::changes_user_files() || !manager.host.follows_machine() {
        return;
    }
    let mut config = manager.config_state.watch();
    let mut capping = Capping::default();
    let start = tokio::time::Instant::now() + CAP_CHECK_INTERVAL;
    let mut check = tokio::time::interval_at(start, CAP_CHECK_INTERVAL);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let cap = limit(&config.borrow_and_update(), &manager.host).map(Cap::of);
        let capped = manager
            .slow_record
            .pass("work memory", memory::cap_memory(cap))
            .await;
        if let Some(line) = capping.observe(cap, capped) {
            log!("{line}");
        }
        tokio::select! {
            changed = config.changed() => if changed.is_err() {
                return;
            },
            _ = check.tick() => {}
        }
    }
}

#[derive(Default)]
struct Capping {
    applied: Option<Option<Cap>>,
    failed: Option<Option<Cap>>,
}

impl Capping {
    fn observe(&mut self, cap: Option<Cap>, outcome: anyhow::Result<bool>) -> Option<String> {
        let changed = match outcome {
            Ok(changed) => changed,
            Err(error) => return self.failure(cap, &error),
        };
        self.failed = None;
        let before = self.applied.replace(cap);
        if !changed {
            return None;
        }
        let corrected = if before == Some(cap) {
            " again: the slice had another cap"
        } else {
            ""
        };
        Some(match cap {
            Some(cap) => format!(
                "work memory capped{corrected}: throttled above {} bytes, killed above {}",
                cap.high, cap.max
            ),
            None => format!("work memory cap lifted{corrected}"),
        })
    }

    fn failure(&mut self, cap: Option<Cap>, error: &anyhow::Error) -> Option<String> {
        if self.failed.replace(cap) == Some(cap) {
            return None;
        }
        match cap {
            Some(_) => Some(format!("work memory not capped: {error:#}")),
            None if matches!(self.applied, Some(Some(_))) => {
                Some(format!("work memory cap not lifted: {error:#}"))
            }
            // Without a limit, a slice this daemon never capped that cannot
            // be read, as without systemd, has no cap to lift.
            None => None,
        }
    }
}

#[cfg(test)]
mod tests;
