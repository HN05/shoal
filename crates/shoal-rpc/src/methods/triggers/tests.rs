use super::*;

#[test]
fn a_run_without_body_or_headers_sends_no_request() {
    assert_eq!(webhook_request(None, BTreeMap::new()), None);
}

#[test]
fn headers_alone_send_a_request_with_an_empty_body() {
    let headers = BTreeMap::from([("X-Event".to_owned(), "push".to_owned())]);

    let request = webhook_request(None, headers);

    let expected = WebhookRequest {
        headers: vec![("X-Event".to_owned(), "push".to_owned())],
        query: Vec::new(),
        body: String::new(),
    };
    assert_eq!(request, Some(expected));
}
