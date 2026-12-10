use super::*;

#[test]
fn a_curve_stores_each_step_as_its_memory_and_millicores() {
    let curve = Curve::new(
        5,
        vec![
            Some(Step {
                memory: 100,
                millicores: Some(1500),
            }),
            None,
            Some(Step {
                memory: 300,
                millicores: None,
            }),
        ],
    );
    let json = serde_json::to_string(&curve).unwrap();
    assert_eq!(
        json,
        r#"{"step_seconds":5,"steps":[[100,1500],null,[300,null]]}"#
    );
    assert_eq!(serde_json::from_str::<Curve>(&json).unwrap(), curve);
}
