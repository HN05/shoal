use super::*;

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
fn an_invalid_proxy_url_is_refused() {
    let invalid = Proxies {
        https: Some("http://[bad".into()),
        ..Proxies::default()
    };
    assert!(invalid.apply(reqwest::Client::builder()).is_err());
}
