use proptest::prelude::*;

use super::*;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    let mut query: HashMap<String, String> = [
        ("client_id", "https://quay.example.com"),
        ("redirect_uri", "https://quay.example.com/signed-in"),
        ("response_type", "code"),
        ("code_challenge_method", "S256"),
        ("state", "app-state"),
        ("device_name", "Quay in Firefox"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    query.insert(
        "code_challenge".into(),
        shoal_protocol::gateway::pkce_challenge(VERIFIER),
    );
    for (name, value) in pairs {
        query.insert((*name).to_owned(), (*value).to_owned());
    }
    query
}

fn granted() -> Granted {
    Granted {
        authorization: authorization(&query(&[])).unwrap(),
        account: "HN05".into(),
    }
}

fn exchange() -> Exchange {
    Exchange {
        client: "https://quay.example.com".into(),
        redirect: "https://quay.example.com/signed-in".into(),
        verifier: VERIFIER.into(),
    }
}

#[test]
fn a_sign_in_returns_to_a_url_its_client_owns() {
    let web = authorization(&query(&[])).unwrap();
    assert_eq!(web.client.as_str(), "https://quay.example.com");
    let native = authorization(&query(&[
        ("client_id", "com.example.Quay"),
        ("redirect_uri", "com.example.quay:/signed-in"),
    ]));
    assert!(native.is_ok(), "{native:?}");

    for (client, redirect) in [
        (
            "https://quay.example.com",
            "https://evil.example.com/signed-in",
        ),
        (
            "https://quay.example.com",
            "http://quay.example.com/signed-in",
        ),
        ("com.example.quay", "https://quay.example.com/signed-in"),
        ("com.example.quay", "com.evil.quay:/signed-in"),
    ] {
        let refused = authorization(&query(&[("client_id", client), ("redirect_uri", redirect)]));
        assert!(refused.is_err(), "{client} returning to {redirect}");
    }
}

#[test]
fn a_trusted_redirect_hears_why_a_sign_in_is_invalid() {
    let invalid = authorization(&query(&[("code_challenge_method", "plain")]));
    let Err(Refused::Invalid {
        redirect, state, ..
    }) = invalid
    else {
        panic!("expected an invalid sign-in, got {invalid:?}");
    };
    assert!(
        redirect
            .with(&[])
            .starts_with("https://quay.example.com/signed-in")
    );
    assert_eq!(state.as_deref(), Some("app-state"));

    let stateless = authorization(&query(&[("state", "")]));
    assert!(matches!(
        stateless,
        Err(Refused::Invalid { state: None, .. })
    ));
    let untrusted = authorization(&query(&[("redirect_uri", "https://evil.example.com/")]));
    assert!(matches!(untrusted, Err(Refused::Untrusted(_))));
}

#[test]
fn a_sign_in_needs_an_s256_challenge_and_every_field() {
    assert!(authorization(&query(&[("code_challenge_method", "plain")])).is_err());
    assert!(authorization(&query(&[("code_challenge", "short")])).is_err());
    assert!(authorization(&query(&[("response_type", "token")])).is_err());
    assert!(authorization(&query(&[("state", "")])).is_err());
    assert!(authorization(&query(&[("device_name", "")])).is_err());
}

#[test]
fn the_redirect_keeps_its_query_and_adds_the_code() {
    let redirect = authorization(&query(&[(
        "redirect_uri",
        "https://quay.example.com/signed-in?popup=1",
    )]))
    .unwrap()
    .redirect;
    assert_eq!(
        redirect.with(&[("code", "c"), ("state", "s t")]),
        "https://quay.example.com/signed-in?popup=1&code=c&state=s+t"
    );
}

#[test]
fn a_decision_is_allow_or_deny() {
    assert_eq!("allow".parse::<Decision>().unwrap(), Decision::Allow);
    assert_eq!("deny".parse::<Decision>().unwrap(), Decision::Deny);
    assert!("yes".parse::<Decision>().is_err());
}

#[test]
fn only_listed_accounts_sign_in() {
    let accounts = ["HN05".to_owned()];
    assert!(allowed(&accounts, "HN05"));
    assert!(!allowed(&accounts, "hn05"));
    assert!(!allowed(&[], "HN05"));
}

#[test]
fn a_code_is_exchanged_by_its_client_with_its_verifier() {
    assert_eq!(exchanged(Some(granted()), &exchange()).unwrap(), granted());
    assert!(exchanged(None, &exchange()).is_err());
    let other_client = Exchange {
        client: "https://evil.example.com".into(),
        ..exchange()
    };
    assert!(exchanged(Some(granted()), &other_client).is_err());
    let other_redirect = Exchange {
        redirect: "https://quay.example.com/elsewhere".into(),
        ..exchange()
    };
    assert!(exchanged(Some(granted()), &other_redirect).is_err());
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn only_the_sign_in_s_own_verifier_exchanges_its_code(verifier in "[A-Za-z0-9_~.-]{43,128}") {
        let presented = Exchange { verifier: verifier.clone(), ..exchange() };
        prop_assert_eq!(exchanged(Some(granted()), &presented).is_ok(), verifier == VERIFIER);
    }
}
