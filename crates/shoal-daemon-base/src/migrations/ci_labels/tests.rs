use super::*;

fn record(kind: &str, key: Vec<Value>) -> Value {
    Value::Map(vec![
        (Value::from("kind"), Value::from(kind)),
        (Value::from("key"), Value::Array(key)),
    ])
}

#[test]
fn only_a_ci_job_s_runs_without_labels_go() {
    let named = || vec![Value::from("ci.yml"), Value::from("rust")];
    let labelled = [named(), vec![Value::Array(vec![Value::from("shoal")])]].concat();
    assert!(lacks_labels(&record("ci_job", named())));
    assert!(!lacks_labels(&record("ci_job", labelled)));
    assert!(!lacks_labels(&record("command", named())));
}
