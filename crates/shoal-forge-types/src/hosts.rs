//! The forge a host serves, as a link of the host reads without asking it:
//! by the route the link uses, else by the host's name. Requests ask the
//! host through `shoal-forge`'s `ForgeRepo::resolve` instead.
use crate::backends::ForgeKind;

/// The forge `host` serves, without asking the host. `routed` holds the
/// forges whose route a link of the host uses, and is empty for a link
/// without one.
pub fn detect(host: &str, routed: &[ForgeKind]) -> ForgeKind {
    ForgeKind::named(host)
        .or(match routed {
            [forge] => Some(*forge),
            _ => None,
        })
        .unwrap_or_else(|| guess(host, routed))
}

/// GitLab for a `gitlab` name label, and otherwise Forgejo, among the forges
/// whose route the link uses, so that a guess still reads the link.
fn guess(host: &str, routed: &[ForgeKind]) -> ForgeKind {
    let gitlab = host.split(['.', ':']).any(|label| label == "gitlab");
    let guesses = gitlab.then_some(ForgeKind::GitLab).into_iter();
    (guesses
        .chain([ForgeKind::Forgejo])
        .chain(routed.iter().copied()))
    .find(|forge| routed.is_empty() || routed.contains(forge))
    .unwrap_or(ForgeKind::Forgejo)
}

#[cfg(test)]
mod tests;
