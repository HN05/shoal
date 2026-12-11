use super::*;

#[test]
fn a_route_drops_the_path_of_the_public_url() {
    let url: WebUrl = "https://example.com/shoal".parse().unwrap();
    assert_eq!(routed(&url, "/shoal/token"), "/token");
    assert_eq!(routed(&url, "/token"), "/token");
    assert_eq!(routed(&url, "/shoalish"), "/shoalish");
    let root: WebUrl = "https://example.com".parse().unwrap();
    assert_eq!(routed(&root, "/token"), "/token");
}
