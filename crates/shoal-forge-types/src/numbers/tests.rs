use super::*;

#[test]
fn a_forge_number_serializes_as_the_number_it_holds() {
    let run = RunNumber::new(42);
    assert_eq!(serde_json::to_value(run).unwrap(), serde_json::json!(42));
    assert_eq!(
        serde_json::from_value::<RunNumber>(serde_json::json!(42)).unwrap(),
        run
    );
}

#[test]
fn an_item_number_prints_as_its_kind_s_selector() {
    let selectors = [
        IssueNumber::new(42).selector(),
        PullNumber::new(12).selector(),
        RunNumber::new(2765).selector(),
    ];
    let printed: Vec<_> = selectors.iter().map(ToString::to_string).collect();
    assert_eq!(printed, ["i42", "pr12", "ci2765"]);
}
