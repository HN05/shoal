use serde_json::json;

use super::*;

#[test]
fn a_body_makes_a_request_a_post_unless_it_names_a_method() {
    let read = RawRequest::new(None, "repos/a/b".into(), None).unwrap();
    let posted = RawRequest::new(None, "repos/a/b/labels".into(), Some(json!({}))).unwrap();
    let named = RawRequest::new(Some(HttpMethod::Patch), "repos/a/b".into(), Some(json!({})));

    assert_eq!(read.method, HttpMethod::Get);
    assert_eq!(posted.method, HttpMethod::Post);
    assert_eq!(named.unwrap().method, HttpMethod::Patch);
}

#[test]
fn a_new_request_refuses_a_path_outside_the_api() {
    let error = RawRequest::new(None, "../user".into(), None).unwrap_err();
    assert!(error.to_string().contains(".."), "{error}");
}
