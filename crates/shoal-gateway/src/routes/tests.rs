use std::convert::Infallible;

use http_body_util::StreamBody;
use hyper::body::{Bytes, Frame};

use super::*;

/// A body that never arrives.
type Stalled = StreamBody<futures_util::stream::Pending<Result<Frame<Bytes>, Infallible>>>;

/// A form whose body never arrives.
fn stalled() -> Request<Stalled> {
    let body = StreamBody::new(futures_util::stream::pending());
    let mut request = Request::new(body);
    let form = HeaderValue::from_static("application/x-www-form-urlencoded");
    request.headers_mut().insert(header::CONTENT_TYPE, form);
    request
}

#[tokio::test(start_paused = true)]
async fn a_form_whose_body_never_arrives_times_out() {
    let refused = form(stalled()).await.unwrap_err();
    assert_eq!(refused.status(), StatusCode::REQUEST_TIMEOUT);
}

#[tokio::test]
async fn a_form_reads_its_fields() {
    let mut request = Request::new(http_body_util::Full::new(Bytes::from("a=1&b=two+words")));
    let form_type = HeaderValue::from_static("application/x-www-form-urlencoded");
    request
        .headers_mut()
        .insert(header::CONTENT_TYPE, form_type);
    let fields = form(request).await.unwrap();
    assert_eq!(fields["a"], "1");
    assert_eq!(fields["b"], "two words");
}

#[test]
fn a_route_drops_the_path_of_the_public_url() {
    let url: WebUrl = "https://example.com/shoal".parse().unwrap();
    assert_eq!(routed(&url, "/shoal/token"), "/token");
    assert_eq!(routed(&url, "/token"), "/token");
    assert_eq!(routed(&url, "/shoalish"), "/shoalish");
    let root: WebUrl = "https://example.com".parse().unwrap();
    assert_eq!(routed(&root, "/token"), "/token");
}
