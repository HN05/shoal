use super::*;

#[test]
fn a_curve_stores_each_step_as_an_array() {
    let curve = Curve::new(
        5,
        vec![
            Some(Step {
                memory: 100,
                millicores: Some(1500),
                concurrency: Some(8),
                programs: [("rustc".to_owned(), 3)].into(),
            }),
            None,
            Some(Step {
                memory: 300,
                millicores: None,
                concurrency: None,
                programs: Programs::new(),
            }),
        ],
    );
    let json = serde_json::to_string(&curve).unwrap();
    assert_eq!(
        json,
        r#"{"step_seconds":5,"steps":[[100,1500,8,{"rustc":3}],null,[300,null,null,{}]]}"#
    );
    assert_eq!(serde_json::from_str::<Curve>(&json).unwrap(), curve);
}
