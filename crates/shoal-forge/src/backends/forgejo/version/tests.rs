use super::*;

#[test]
fn forgejo_versions_name_their_release_and_gitea_versions_none() {
    assert_eq!(forgejo_release("17.0.1+gitea-1.22.0"), Some(17));
    assert_eq!(
        forgejo_release("18.0.0-dev-42-abc123+gitea-1.22.0"),
        Some(18)
    );
    assert_eq!(forgejo_release("1.25.0"), None);
    assert_eq!(forgejo_release("1.26.0+dev-12-gabc123"), None);
    assert_eq!(forgejo_release(""), None);
}

#[test]
fn servers_name_the_gitea_api_they_serve() {
    assert_eq!(gitea_api("17.0.1+gitea-1.22.0"), Some((1, 22)));
    assert_eq!(gitea_api("1.18.5"), Some((1, 18)));
    assert_eq!(gitea_api("1.26.0+dev-12-gabc123"), Some((1, 26)));
    assert_eq!(gitea_api("1.19.0-2"), Some((1, 19)));
    assert_eq!(gitea_api(""), None);
}
