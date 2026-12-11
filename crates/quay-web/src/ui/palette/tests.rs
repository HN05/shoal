use super::*;

#[test]
fn a_key_that_composes_text_is_left_to_the_input_method() {
    for name in ["Enter", "ArrowDown", "ArrowUp", "Escape"] {
        assert_eq!(Key::of(name, true), None, "{name}");
    }
}

#[test]
fn enter_runs_the_selected_item_once_the_text_is_composed() {
    assert_eq!(Key::of("Enter", false), Some(Key::Run));
}
