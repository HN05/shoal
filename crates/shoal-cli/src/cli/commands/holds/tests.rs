use super::ensure_thread_alone;

#[test]
fn a_thread_hold_refuses_a_space_beside_its_thread() {
    let refused = ensure_thread_alone(Some(&"s3".parse().unwrap()))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("s3/t2"), "{refused}");
    ensure_thread_alone(None).unwrap();
}
