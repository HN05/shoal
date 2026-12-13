use anyhow::{Result, bail};
use shoal_ids::member_ids::MemberId;

use super::{KeptPackage, KeptState};
use crate::time::UnixTime;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Change<'a> {
    Listed(Option<&'a MemberId>),
    Retired(&'a MemberId),
    Revoked,
    NotAtRisk { out_of_risk: bool },
}

pub(super) fn keeps(state: KeptState, kept: &KeptPackage, change: Change<'_>) -> bool {
    match change {
        Change::Listed(owner) => owner == Some(&kept.member),
        Change::Retired(member) => &kept.member != member,
        Change::Revoked => false,
        Change::NotAtRisk { out_of_risk } => !out_of_risk || state == KeptState::HandedOver,
    }
}

pub(super) fn arrived(
    kept: Option<(KeptState, &KeptPackage)>,
    (member, built_at): (&MemberId, UnixTime),
    handed_over: bool,
) -> Result<KeptState> {
    let same_machine = kept.filter(|(_, kept)| &kept.member == member);
    if same_machine.is_some_and(|(_, kept)| kept.built_at > built_at) {
        bail!("the hub keeps a newer package of this space from this machine");
    }
    let was_handed_over = same_machine.is_some_and(|(state, _)| state == KeptState::HandedOver);
    Ok(match handed_over || was_handed_over {
        true => KeptState::HandedOver,
        false => KeptState::Kept,
    })
}

#[cfg(test)]
mod tests;
