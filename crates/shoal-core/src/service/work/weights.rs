//! Weighting the tiers' slices of the work slice against each other.
use shoal_protocol::executions::Tier;

use crate::process::{tier::weight, work_slice::TIER_SLICES};

/// Give each tier's slice its CPU and I/O weight, unless it has it
/// already. Whether a slice had other weights, which it changed.
pub async fn weigh_tiers() -> anyhow::Result<bool> {
    let mut changed = false;
    for (tier, slice) in TIER_SLICES {
        changed |= super::set_properties(slice, &properties(tier)).await?;
    }
    Ok(changed)
}

/// The properties of `tier`'s slice that give it its weights.
fn properties(tier: Tier) -> [String; 2] {
    let weight = weight(tier);
    [format!("CPUWeight={weight}"), format!("IOWeight={weight}")]
}
