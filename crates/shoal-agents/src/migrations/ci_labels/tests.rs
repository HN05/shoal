use super::*;

fn map(fields: Vec<(&str, Value)>) -> Value {
    let fields = fields.into_iter();
    Value::Map(
        fields
            .map(|(name, value)| (Value::from(name), value))
            .collect(),
    )
}

fn wait(run: Value) -> Value {
    map(vec![("queued_at", Value::from(10)), ("run", run)])
}

fn ci_job(labels: Option<Value>) -> Value {
    let mut job = vec![
        ("workflow", Value::from("ci.yml")),
        ("name", Value::from("rust")),
    ];
    job.extend(labels.map(|labels| ("labels", labels)));
    map(vec![("ci_job", map(job))])
}

fn migrated(run: Value) -> Value {
    let mut record = wait(run);
    forget_unlabelled_run(&mut record).unwrap();
    record
}

#[test]
fn a_wait_forgets_a_ci_run_without_labels_and_keeps_its_details() {
    assert_eq!(migrated(ci_job(None)), wait(Value::Nil));
}

#[test]
fn a_wait_keeps_every_other_run() {
    let labels = Value::Array(vec![Value::from("shoal")]);
    let command = map(vec![("command", map(vec![("named", Value::from("test"))]))]);
    let runs = [
        ci_job(Some(labels)),
        command,
        Value::from("seed_build"),
        Value::Nil,
    ];
    for run in runs {
        assert_eq!(migrated(run.clone()), wait(run));
    }
}
