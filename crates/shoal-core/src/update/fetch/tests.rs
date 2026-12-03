use super::*;

fn verdict(url: &str) -> bool {
    allowed(Url::parse(url).expect("a URL")).is_ok()
}

#[test]
fn only_https_or_http_to_this_machine_is_fetched() {
    assert!(verdict("https://github.com/HN05/shoal/releases"));
    assert!(verdict("http://127.0.0.1:8080/releases"));
    assert!(verdict("http://[::1]:8080/releases"));
    assert!(verdict("http://localhost/releases"));
    assert!(!verdict("http://github.com/HN05/shoal/releases"));
    assert!(!verdict("http://10.0.0.1/releases"));
    assert!(!verdict("file:///tmp/releases"));
    assert!(!verdict("ftp://127.0.0.1/releases"));
}
