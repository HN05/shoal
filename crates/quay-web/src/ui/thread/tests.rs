use quay_core::views::thread::UsageView;

use super::usage_line;

#[test]
fn a_usage_line_names_the_model_when_the_session_tells_it() {
    let usage = |model: Option<&str>| UsageView {
        model: model.map(str::to_owned),
        context: "84k".to_owned(),
    };

    assert_eq!(usage_line(&usage(Some("opus"))), "opus · 84k context");
    assert_eq!(usage_line(&usage(None)), "84k context");
}
