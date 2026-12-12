use super::*;

#[test]
fn a_web_url_keeps_its_path_without_a_trailing_slash() {
    let url: WebUrl = "https://example.com:8443/shoal/".parse().unwrap();
    assert_eq!(url.as_str(), "https://example.com:8443/shoal");
    assert_eq!(url.origin(), "https://example.com:8443");
    assert_eq!(
        url.join("/callback"),
        "https://example.com:8443/shoal/callback"
    );
}

#[test]
fn a_web_url_refuses_another_scheme_a_query_or_no_host() {
    for refused in [
        "ftp://example.com",
        "https://",
        "https://a.com/?x",
        "example.com",
    ] {
        assert!(refused.parse::<WebUrl>().is_err(), "{refused}");
    }
}

#[test]
fn a_pkce_challenge_is_the_rfc_example() {
    // RFC 7636, Appendix B.
    let challenge = pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
    assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}
