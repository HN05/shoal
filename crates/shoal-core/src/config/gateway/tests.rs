use super::*;

fn forges(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn enabled() -> Gateway {
    Gateway {
        enabled: true,
        provider: Provider {
            issuer: None,
            client_id: Some("shoal".into()),
            client_secret: Some(Value::Written("secret".into())),
        },
        ..Gateway::default()
    }
}

#[test]
fn the_issuer_defaults_to_the_one_forge_of_the_repositories() {
    let gateway = enabled();
    let issuer = gateway
        .issuer(&forges(&["https://git.example.com"]))
        .unwrap();
    assert_eq!(issuer.as_str(), "https://git.example.com");

    let several = gateway.issuer(&forges(&["https://a.example.com", "https://b.example.com"]));
    let error = several.unwrap_err().to_string();
    assert!(
        error.contains("https://a.example.com, https://b.example.com"),
        "{error}"
    );
    assert!(gateway.issuer(&forges(&[])).is_err());
}

#[test]
fn a_set_issuer_wins_over_the_forge_hosts() {
    let mut gateway = enabled();
    gateway.provider.issuer = Some("https://id.example.com/".parse().unwrap());
    let issuer = gateway
        .issuer(&forges(&["https://git.example.com"]))
        .unwrap();
    assert_eq!(issuer.as_str(), "https://id.example.com");
}

#[test]
fn the_advertised_url_defaults_to_the_listen_address() {
    let mut gateway = enabled();
    assert_eq!(gateway.advertised().as_str(), "http://127.0.0.1:7475");
    gateway.url = Some("https://shoal-api.example.ts.net".parse().unwrap());
    assert_eq!(
        gateway.advertised().as_str(),
        "https://shoal-api.example.ts.net"
    );
}

#[test]
fn an_enabled_gateway_needs_its_client_id_and_secret() {
    assert!(enabled().validate().is_ok());
    assert!(Gateway::default().validate().is_ok());
    let mut without_secret = enabled();
    without_secret.provider.client_secret = None;
    assert!(without_secret.validate().is_err());
    let mut without_id = enabled();
    without_id.provider.client_id = None;
    assert!(without_id.validate().is_err());
    let mut empty_account = enabled();
    empty_account.accounts = vec![" ".into()];
    assert!(empty_account.validate().is_err());
}
