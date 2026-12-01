use super::*;

fn own() -> Vec<OsString> {
    vec!["view".into()]
}

fn registered() -> Option<Arguments> {
    Some(Box::new(|| vec!["watch".into(), "--resume".into()]))
}

#[test]
fn a_command_without_a_change_continues_with_its_own_arguments() {
    assert_eq!(resume_point(None, false, own), Some(own()));
}

#[test]
fn an_answered_change_leaves_a_command_no_resume_point() {
    assert_eq!(resume_point(None, true, own), None);
}

#[test]
fn a_registered_point_replaces_the_own_arguments_after_a_change() {
    let point = resume_point(registered(), true, own);
    assert_eq!(point, Some(vec!["watch".into(), "--resume".into()]));
}

#[test]
fn only_a_protocol_change_after_a_replacement_hands_over() {
    let point = || Some(own());
    assert_eq!(hand_over_plan(false, true, point), HandOver::Fail);
    assert_eq!(hand_over_plan(true, false, point), HandOver::Fail);
    assert_eq!(hand_over_plan(true, true, point), HandOver::Continue(own()));
    assert_eq!(hand_over_plan(true, true, || None), HandOver::RunAgain);
}
