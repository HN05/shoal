use rmpv::Value;

use super::unknown_in_each_step;

fn map(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(name, value)| (Value::from(name), value))
            .collect(),
    )
}

/// A `run_usage` record of one run whose curve holds `steps`.
fn record(steps: Vec<Value>) -> Value {
    let curve = map(vec![
        ("step_seconds", Value::from(5)),
        ("steps", Value::Array(steps)),
    ]);
    map(vec![(
        "runs",
        Value::Array(vec![map(vec![("curve", curve)])]),
    )])
}

fn step(memory: u64) -> Value {
    Value::Array(vec![
        Value::from(memory),
        Value::Nil,
        Value::from(2),
        Value::Array(vec![]),
    ])
}

#[test]
fn each_stored_step_gains_an_unknown_fifo_and_empty_steps_stay_empty() {
    let mut stored = record(vec![step(100), Value::Nil]);
    unknown_in_each_step(&mut stored).unwrap();
    let Value::Array(mut known) = step(100) else {
        unreachable!()
    };
    known.push(Value::from("unknown"));
    assert_eq!(stored, record(vec![Value::Array(known), Value::Nil]));
}

#[test]
fn a_step_that_says_what_it_showed_of_the_fifo_stays() {
    let mut values = vec![
        Value::from(100),
        Value::Nil,
        Value::Nil,
        Value::Array(vec![]),
    ];
    values.push(Value::from("read"));
    let mut stored = record(vec![Value::Array(values.clone())]);
    unknown_in_each_step(&mut stored).unwrap();
    assert_eq!(stored, record(vec![Value::Array(values)]));
}
