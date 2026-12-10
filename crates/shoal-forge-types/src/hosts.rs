use crate::backends::ForgeKind;

pub fn detect(host: &str, routed: &[ForgeKind]) -> ForgeKind {
    ForgeKind::named(host)
        .or(match routed {
            [forge] => Some(*forge),
            _ => None,
        })
        .unwrap_or_else(|| guess(host, routed))
}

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
