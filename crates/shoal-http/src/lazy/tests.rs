use super::*;

#[test]
fn clones_share_the_client_the_first_use_builds() {
    let lazy = LazyClient::new(Proxies::default());
    let clone = lazy.clone();
    let first = std::ptr::from_ref(lazy.get().expect("a client without proxies builds"));
    let second = std::ptr::from_ref(clone.get().expect("the client is built"));
    assert_eq!(first, second);
}
