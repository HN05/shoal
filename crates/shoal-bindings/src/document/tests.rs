use serde_json::json;

use super::*;
use crate::test_support::{document, post_params};

#[test]
fn a_dangling_reference_names_the_method_and_param() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "code", "schema": {"$ref": "#/components/schemas/CodeRef"}},
    ]);

    let error = Document::parse(&document(params, json!({}))).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "method shoal/threads/post, param code",
            "refers to the missing schema CodeRef"
        )
    );
}

#[test]
fn a_document_whose_references_resolve_parses() {
    let document = Document::parse(&document(post_params(), json!({}))).unwrap();

    assert_eq!(document.info.version, "0.3");
    assert_eq!(document.methods[0].target.as_deref(), Some("thread"));
}
