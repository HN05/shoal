use super::*;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn proxies(variables: &[(&str, &str)]) -> Proxies {
    Proxies::from_variables(|name| {
        (variables.iter())
            .find(|(variable, _)| *variable == name)
            .map(|(_, value)| (*value).to_owned())
    })
}

#[test]
fn reads_each_variable_in_either_case_the_lowercase_first() {
    let read = proxies(&[
        ("https_proxy", "http://lower:3128"),
        ("HTTPS_PROXY", "http://upper:3128"),
        ("HTTP_PROXY", "http://plain:3128"),
        ("ALL_PROXY", "socks5://all:1080"),
        ("no_proxy", "localhost,.lan"),
    ]);
    assert_eq!(
        read,
        Proxies {
            https: Some("http://lower:3128".into()),
            http: Some("http://plain:3128".into()),
            all: Some("socks5://all:1080".into()),
            exempt: Some("localhost,.lan".into()),
        }
    );
}

#[test]
fn an_empty_variable_names_no_proxy() {
    assert_eq!(proxies(&[("https_proxy", " ")]), Proxies::default());
}

#[test]
fn an_unreadable_proxy_breaks_only_the_requests_it_would_carry() {
    let proxies = Proxies {
        https: Some("http://proxy.lan:3128".into()),
        all: Some("http://[bad".into()),
        ..Proxies::default()
    };
    let routes = proxies.apply(reqwest::Client::builder());
    assert_eq!(
        routes.broken.carriers,
        Carriers {
            https: None,
            http: Some("all_proxy"),
        }
    );
    assert_eq!(routes.hosts, ["proxy.lan"]);
}

#[test]
fn a_scheme_s_own_proxy_wins_over_the_one_for_all() {
    let proxies = Proxies {
        https: Some("http://[bad".into()),
        all: Some("socks5h://socks.lan:1080".into()),
        ..Proxies::default()
    };
    let routes = proxies.apply(reqwest::Client::builder());
    assert_eq!(
        routes.broken.of(&url("https://forge.lan/")),
        Some("https_proxy")
    );
    assert_eq!(routes.broken.of(&url("http://forge.lan/")), None);
    assert_eq!(routes.hosts, ["socks.lan"]);
}

#[test]
fn an_exempt_host_goes_direct_whatever_its_proxy() {
    let proxies = Proxies {
        https: Some("http://[bad".into()),
        exempt: Some("localhost, .lan".into()),
        ..Proxies::default()
    };
    let broken = proxies.apply(reqwest::Client::builder()).broken;
    assert_eq!(broken.of(&url("https://forge.lan/x")), None);
    assert_eq!(broken.of(&url("https://localhost/x")), None);
    assert_eq!(
        broken.of(&url("https://forge.example/x")),
        Some("https_proxy")
    );
    let every = Proxies {
        exempt: Some("*".into()),
        ..proxies
    };
    let broken = every.apply(reqwest::Client::builder()).broken;
    assert_eq!(broken.of(&url("https://forge.example/x")), None);
}

#[test]
fn a_proxy_of_a_scheme_reqwest_cannot_use_is_unreadable() {
    for url in ["ftp://proxy.lan:3128", "http://[bad"] {
        assert!(!usable(url), "{url}");
    }
    for url in [
        "proxy.lan:3128",
        "https://proxy.lan",
        "socks5h://proxy.lan:1080",
    ] {
        assert!(usable(url), "{url}");
    }
}

#[test]
fn a_proxy_without_a_scheme_names_its_host() {
    assert_eq!(proxy_host("Proxy.lan:3128").as_deref(), Some("proxy.lan"));
    assert_eq!(
        proxy_host("http://user:pw@proxy.lan").as_deref(),
        Some("proxy.lan")
    );
}
