//! The decisions over a package the hub keeps: which state a package that
//! arrives takes, and whether a package stays as its space or its machine
//! changes. Each is a pure function of the kept package and an event.
use anyhow::{Result, bail};
use shoal_ids::member_ids::MemberId;

use super::{KeptPackage, KeptState};
use crate::time::UnixTime;

/// What happens to the space or the machine of a package the hub keeps.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Change<'a> {
    /// The directory lists the space under `owner` now, as once it moved
    /// or another machine took it over, or under no machine once it ended.
    Listed(Option<&'a MemberId>),
    /// The machine `member` retired its copy of the space, which another
    /// machine took over.
    Retired(&'a MemberId),
    /// The hub revoked the package's machine.
    Revoked,
    /// The package's machine reported that it is not at risk. It is out of
    /// risk when it is `always_on` and not dark, so it keeps no packages on
    /// the hub.
    NotAtRisk { out_of_risk: bool },
}

/// Whether the hub keeps the package `kept`, in `state`, once `change`
/// happened. A package a hand-over sent stays out of risk, since the hub
/// may still continue its space from it.
pub(super) fn keeps(state: KeptState, kept: &KeptPackage, change: Change<'_>) -> bool {
    match change {
        Change::Listed(owner) => owner == Some(&kept.member),
        Change::Retired(member) => &kept.member != member,
        Change::Revoked => false,
        Change::NotAtRisk { out_of_risk } => !out_of_risk || state == KeptState::HandedOver,
    }
}

/// The state a package of its space that `member` built at `built_at` takes
/// in place of `kept`, the package the hub keeps of that space, with a
/// hand-over or not. A package of a space a hand-over sent stays handed
/// over, as do the later ones of the same machine. Refuses one built before
/// the package of the same machine the hub keeps.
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
