use shoal_protocol::executions::Tier;

use crate::process::{tier::weight, work_slice::TIER_SLICES};

pub async fn weigh_tiers() -> anyhow::Result<bool> {
    let mut changed = false;
    for (tier, slice) in TIER_SLICES {
        changed |= super::set_properties(slice, &properties(tier)).await?;
    }
    Ok(changed)
}

fn properties(tier: Tier) -> [String; 2] {
    let weight = weight(tier);
    [format!("CPUWeight={weight}"), format!("IOWeight={weight}")]
}
