use super::*;

#[test]
fn a_host_reads_as_its_name_its_links_route_or_a_guess_the_route_allows() {
    for (host, routed, kind) in [
        ("github.com", &[ForgeKind::Forgejo][..], ForgeKind::GitHub),
        ("ghe.corp.example", &[ForgeKind::GitHub], ForgeKind::GitHub),
        ("gitlab.corp.example", &[], ForgeKind::GitLab),
        ("git.corp.example", &[], ForgeKind::Forgejo),
        ("mygitlab.example", &[], ForgeKind::Forgejo),
        (
            "gitlab.corp.example",
            &[ForgeKind::GitHub, ForgeKind::Forgejo],
            ForgeKind::Forgejo,
        ),
        (
            "git.corp.example",
            &[ForgeKind::GitHub, ForgeKind::Bitbucket],
            ForgeKind::GitHub,
        ),
    ] {
        assert_eq!(detect(host, routed), kind, "{host} {routed:?}");
    }
}
