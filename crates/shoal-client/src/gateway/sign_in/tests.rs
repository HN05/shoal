use super::*;

const REDIRECT: &str = "com.example.quay:/signed-in";

fn sign_in() -> SignIn {
    SignIn {
        gateway: "https://shoal.example.com/gateway".parse().unwrap(),
        client: "com.example.quay".parse().unwrap(),
        redirect: REDIRECT.into(),
        name: "Quay on iPad".parse().unwrap(),
    }
}

fn secrets() -> Secrets {
    Secrets {
        verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
        state: "the-state".into(),
    }
}

#[test]
fn a_sign_in_starts_at_the_gateways_authorize_with_the_verifiers_challenge() {
    let url = url::Url::parse(&authorize_url(&sign_in(), &secrets())).unwrap();

    assert_eq!(url.path(), "/gateway/authorize");
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], "com.example.quay");
    assert_eq!(query["redirect_uri"], REDIRECT);
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["code_challenge"], pkce_challenge(&secrets().verifier));
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["state"], "the-state");
    assert_eq!(query["device_name"], "Quay on iPad");
}

#[test]
fn the_code_comes_back_with_the_state_the_sign_in_started_with() {
    let returned = format!("{REDIRECT}?code=the-code&state=the-state");

    assert_eq!(
        code_of(REDIRECT, &returned, "the-state").unwrap(),
        "the-code"
    );
}

#[test]
fn a_return_elsewhere_or_with_another_state_is_refused() {
    for returned in [
        "com.example.evil:/signed-in?code=c&state=the-state",
        "com.example.quay:/elsewhere?code=c&state=the-state",
        "com.example.quay:/signed-in?code=c&state=another",
        "com.example.quay:/signed-in?code=c",
    ] {
        assert!(
            code_of(REDIRECT, returned, "the-state").is_err(),
            "{returned}"
        );
    }
}

#[test]
fn oauths_error_fails_the_sign_in_with_its_description() {
    let returned = format!(
        "{REDIRECT}?error=access_denied&error_description=the+account+may+not&state=the-state"
    );

    let error = code_of(REDIRECT, &returned, "the-state").unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("access_denied"), "{message}");
    assert!(message.contains("the account may not"), "{message}");
}

#[test]
fn a_web_redirect_matches_however_the_gateway_writes_it() {
    let redirect = "https://quay.example.com";
    let returned = "https://quay.example.com/?state=s&code=c";

    assert_eq!(code_of(redirect, returned, "s").unwrap(), "c");
}

#[test]
fn a_redirect_keeps_its_own_query_parameters() {
    let redirect = "https://quay.example.com/callback?tenant=a";

    let returned = "https://quay.example.com/callback?tenant=a&code=c&state=s";
    assert_eq!(code_of(redirect, returned, "s").unwrap(), "c");
    let elsewhere = "https://quay.example.com/callback?tenant=b&code=c&state=s";
    assert!(code_of(redirect, elsewhere, "s").is_err());
}

#[test]
fn the_code_is_exchanged_with_its_verifier_for_the_same_redirect_and_client() {
    let form = exchange_form(&sign_in(), "the-code", "the-verifier");

    let form: HashMap<_, _> = form.into_iter().collect();
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["code"], "the-code");
    assert_eq!(form["code_verifier"], "the-verifier");
    assert_eq!(form["redirect_uri"], REDIRECT);
    assert_eq!(form["client_id"], "com.example.quay");
}

#[test]
fn each_sign_in_draws_a_verifier_a_challenge_takes() {
    let first = Secrets::draw().unwrap();
    let second = Secrets::draw().unwrap();

    assert_eq!(first.verifier.len(), 43);
    assert_ne!(first.verifier, second.verifier);
    assert_ne!(first.state, second.state);
}
