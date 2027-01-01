use super::{Manager, log};
use crate::service::work::weights;

/// Corrects weights something else changed, or ones it could not set.
const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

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

#[derive(Default)]
struct Weighing {
    reached: bool,
    failing: bool,
}

impl Weighing {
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
