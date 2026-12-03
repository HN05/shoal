use super::*;

/// The environment with `variables` set.
fn environment(variables: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let variables: Vec<(String, String)> = (variables.iter())
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| {
        (variables.iter())
            .find(|(variable, _)| variable == name)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn a_diverted_debug_build_goes_through_no_proxy() {
    let variables = environment(&[
        (TEST_FORGE, "http://127.0.0.1:4000"),
        ("http_proxy", "http://proxy.example:3128"),
        ("https_proxy", "http://proxy.example:3128"),
    ]);
    assert_eq!(
        route(variables, true),
        Route::Diverted("http://127.0.0.1:4000".into())
    );
}

#[test]
fn a_release_build_ignores_the_scripted_forge() {
    let variables = environment(&[
        (TEST_FORGE, "http://127.0.0.1:4000"),
        ("https_proxy", "http://proxy.example:3128"),
    ]);
    let Route::Proxied(proxies) = route(variables, false) else {
        panic!("a release build diverted its forge requests");
    };
    assert_eq!(proxies.https.as_deref(), Some("http://proxy.example:3128"));
}
