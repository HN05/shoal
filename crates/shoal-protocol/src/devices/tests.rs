use super::*;

#[test]
fn a_client_is_a_web_origin_or_an_app_id() {
    let origin: ClientId = "HTTPS://Quay.Example.com:8443".parse().unwrap();
    assert_eq!(
        origin,
        ClientId::Origin("https://quay.example.com:8443".into())
    );
    let app: ClientId = "com.example.Quay-iOS".parse().unwrap();
    assert_eq!(app, ClientId::App("com.example.Quay-iOS".into()));
    let local: ClientId = "http://[::1]:3000".parse().unwrap();
    assert_eq!(local.as_str(), "http://[::1]:3000");
}

#[test]
fn a_client_refuses_a_path_another_scheme_or_a_bare_word() {
    for refused in [
        "https://quay.example.com/app",
        "https://quay.example.com?x",
        "ftp://quay.example.com",
        "https://",
        "quay",
        "com..quay",
        "com.example quay",
        "",
    ] {
        assert!(refused.parse::<ClientId>().is_err(), "{refused}");
    }
    let long = format!("com.{}", "a".repeat(MAX_CLIENT_CHARS));
    assert!(long.parse::<ClientId>().is_err());
}

#[test]
fn a_client_reads_back_what_it_writes() {
    let client: ClientId = "https://quay.example.com".parse().unwrap();
    let json = serde_json::to_value(&client).unwrap();
    assert_eq!(json, serde_json::json!("https://quay.example.com"));
    assert_eq!(serde_json::from_value::<ClientId>(json).unwrap(), client);
    assert!(serde_json::from_value::<ClientId>(serde_json::json!("quay")).is_err());
}

#[test]
fn a_device_s_name_is_one_trimmed_short_line() {
    let name: DeviceName = "  Quay on iPhone ".parse().unwrap();
    assert_eq!(name.as_str(), "Quay on iPhone");
    let longest = "é".repeat(MAX_DEVICE_NAME_CHARS);
    assert!(longest.parse::<DeviceName>().is_ok());
    for refused in [
        String::new(),
        "  ".into(),
        "Quay\non iPhone".into(),
        format!("{longest}é"),
    ] {
        assert!(refused.parse::<DeviceName>().is_err(), "{refused:?}");
    }
}

#[test]
fn a_secret_s_debug_hides_it() {
    let token = AccessToken::from("secret".to_owned());
    assert_eq!(format!("{token:?}"), "AccessToken(<redacted>)");
    assert_eq!(token.expose(), "secret");
}
