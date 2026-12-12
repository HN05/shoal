use super::*;
use crate::config::modes::{ModeShape, Weight};

#[test]
fn an_items_labels_name_its_mode() {
    let modes = [("plan", "needs-plan"), ("worker", "planned")];
    let mode = |labels: &[&str]| {
        let labels: Vec<String> = labels.iter().map(|label| (*label).into()).collect();
        labelled_mode("i7".into(), modes, &labels)
    };
    assert_eq!(
        mode(&["type/bug", "planned"]),
        LabelledMode::Called(ModeName::DEFAULT)
    );
    assert_eq!(mode(&["needs-plan"]), LabelledMode::Called(ModeName::PLAN));
    assert_eq!(mode(&["type/bug"]), LabelledMode::Unlabelled);
    let LabelledMode::Several(several) = mode(&["needs-plan", "planned"]) else {
        panic!("the labels of two modes call for one");
    };
    assert_eq!(several.item, "i7");
    assert_eq!(
        several.modes,
        [
            (ModeName::PLAN, "needs-plan".to_owned()),
            (ModeName::DEFAULT, "planned".to_owned())
        ]
    );
}

#[test]
fn only_modes_that_fit_the_arguments_count_their_labels() {
    let shape = |worktree, label: &str| ModeShape {
        worktree,
        branch: true,
        repository: true,
        weight: Weight::Heavy,
        label: Some(label.into()),
    };
    let modes = ModeShapes::from([
        ("plan".into(), shape(false, "needs-plan")),
        ("worker".into(), shape(true, "planned")),
    ]);
    let on_pr = Launch {
        target: Some("https://forge.example/o/r/pulls/8".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(labelled(&on_pr, &modes).unwrap(), [("worker", "planned")]);
    let on_issue = Launch {
        target: Some("https://forge.example/o/r/issues/7".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(labelled(&on_issue, &modes).unwrap().len(), 2);
}

#[test]
fn a_launch_takes_the_mode_its_labels_call_for_under_the_modes_given() {
    let shape = |label: &str| ModeShape {
        worktree: true,
        branch: true,
        repository: true,
        weight: Weight::Heavy,
        label: Some(label.into()),
    };
    let on_issue = Launch {
        target: Some("https://forge.example/o/r/issues/7".parse().unwrap()),
        ..Launch::default()
    };
    let labels = ["hotfix".to_owned()];
    let here = ModeShapes::from([("hotfix".into(), shape("hotfix"))]);
    let mode = mode_for_labels(&on_issue, &here, &labels).unwrap();
    assert_eq!(mode, Some(ModeName::from("hotfix")));
    let elsewhere = ModeShapes::from([("hotfix".into(), shape("urgent"))]);
    assert_eq!(
        mode_for_labels(&on_issue, &elsewhere, &labels).unwrap(),
        None
    );
    let named = Launch {
        mode: Some(ModeName::PLAN),
        ..on_issue
    };
    let mode = mode_for_labels(&named, &here, &labels).unwrap();
    assert_eq!(mode, Some(ModeName::PLAN));
}
