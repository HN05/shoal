use super::*;

/// What hosts answered, one of each forge.
pub(super) fn hosts() -> Vec<StoredHost> {
    [
        ForgeKind::GitHub,
        ForgeKind::Forgejo,
        ForgeKind::GitLab,
        ForgeKind::Bitbucket,
    ]
    .into_iter()
    .map(|kind| StoredHost {
        host: format!("{kind}.example"),
        kind,
        scheme: "https".into(),
    })
    .collect()
}
