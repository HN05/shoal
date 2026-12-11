use std::net::SocketAddr;

use super::*;

/// A sign-in the app started, returning to Quay's page with its state.
fn authorization() -> Authorization {
    let query: HashMap<String, String> = [
        ("client_id", "https://quay.example.com"),
        ("redirect_uri", "https://quay.example.com/signed-in"),
        ("response_type", "code"),
        ("code_challenge_method", "S256"),
        (
            "code_challenge",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        ),
        ("state", "app-state"),
        ("device_name", "Quay in Firefox"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    decide::authorization(&query).unwrap()
}

/// A gateway that keeps no step of a sign-in.
fn full(state: &std::path::Path) -> Gateway {
    let address = SocketAddr::from(([127, 0, 0, 1], 9));
    Gateway::alone(state, address, SignIns::with_room(0))
}

/// The query the app's return to `answer` carries.
fn returned(answer: &Answer) -> HashMap<String, String> {
    let location = answer.headers()[hyper::header::LOCATION].to_str().unwrap();
    let url = url::Url::parse(location).unwrap();
    url.query_pairs().into_owned().collect()
}

#[test]
fn a_full_gateway_returns_the_failure_to_the_app_instead_of_asking() {
    let state = tempfile::tempdir().unwrap();
    let answer = full(state.path()).ask_approval(authorization(), "HN05".into());
    let returned = returned(&answer);
    assert_eq!(returned["error"], "server_error");
    assert_eq!(returned["state"], "app-state");
}

#[test]
fn a_full_gateway_returns_the_failure_to_the_app_instead_of_a_code() {
    let state = tempfile::tempdir().unwrap();
    let answer = full(state.path()).grant(authorization(), "HN05".into());
    let returned = returned(&answer);
    assert_eq!(returned["error"], "server_error");
    assert_eq!(returned["state"], "app-state");
}
