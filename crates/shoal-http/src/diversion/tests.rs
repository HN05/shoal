use super::*;

fn diverted(url: &str) -> Request {
    let server = Url::parse("http://127.0.0.1:4000").unwrap();
    let mut request = Request::new(reqwest::Method::GET, Url::parse(url).unwrap());
    Diversion::to(server).apply(&mut request);
    request
}

#[test]
fn a_request_goes_to_the_server_naming_its_own_url() {
    let request = diverted("https://api.github.com/repos/team/project?page=2");
    assert_eq!(
        request.url().as_str(),
        "http://127.0.0.1:4000/repos/team/project?page=2"
    );
    assert_eq!(
        request.headers()[DIVERTED_FROM],
        "https://api.github.com/repos/team/project?page=2"
    );
}

#[test]
fn a_request_to_loopback_stays_as_it_is() {
    for url in ["http://127.0.0.1:3000/api/v1/version", "http://localhost/x"] {
        let request = diverted(url);
        assert_eq!(request.url().as_str(), url);
        assert!(request.headers().get(DIVERTED_FROM).is_none(), "{url}");
    }
}
