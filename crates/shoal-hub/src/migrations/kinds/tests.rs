use super::*;

fn bound(labels: Option<Value>) -> Value {
    let mut fields = vec![(Value::from("name"), Value::from("rust"))];
    fields.extend(labels.map(|labels| (Value::from("labels"), labels)));
    Value::Map(fields)
}

#[test]
fn only_a_bound_without_labels_goes() {
    assert!(lacks_labels(&bound(None)));
    let labels = Value::Array(vec![Value::from("shoal")]);
    assert!(!lacks_labels(&bound(Some(labels))));
    assert!(!lacks_labels(&bound(Some(Value::Array(Vec::new())))));
}
