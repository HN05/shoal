//! Keeping the CPU and I/O weights of the tiers' slices on Linux, and
//! correcting weights that differ from them.
use super::{Manager, log};
use crate::service::work::weights;

/// How often the daemon checks the slices' weights, so it corrects weights
/// something else changed, or ones it could not set.
const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

/// Keep the tiers' slices at their weights. A development build leaves the
/// slices to the installed Shoal, as its wrappers do.
pub(super) async fn run(manager: std::sync::Arc<Manager>) {
    if !shoal_core::build::changes_user_files() {
        return;
    }
    let mut weighing = Weighing::default();
    let mut check = tokio::time::interval(CHECK_INTERVAL);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        check.tick().await;
        let weighed = manager
            .slow_record
            .pass("tier weights", weights::weigh_tiers())
            .await;
        if let Some(line) = weighing.observe(weighed) {
            log!("{line}");
        }
    }
}

/// What the daemon's checks of the slices' weights found, which decides
/// what the next one logs: each change it makes, and a failure once.
#[derive(Default)]
struct Weighing {
    /// A check reached the slices.
    reached: bool,
    /// The latest check failed.
    failing: bool,
}

impl Weighing {
    /// Follow a check whose `outcome` says whether it changed a slice's
    /// weights, and the line it logs.
    fn observe(&mut self, outcome: anyhow::Result<bool>) -> Option<String> {
        let changed = match outcome {
            Ok(changed) => changed,
            Err(error) => {
                let failed_before = std::mem::replace(&mut self.failing, true);
                return (!failed_before).then(|| format!("tier weights not set: {error:#}"));
            }
        };
        self.failing = false;
        let reached_before = std::mem::replace(&mut self.reached, true);
        changed.then(|| match reached_before {
            true => "tier weights set again: a slice had other weights".to_owned(),
            false => "tier weights set".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests;
