use super::*;

#[test]
fn the_issue_is_picked_before_the_pr_and_the_run() {
    let launch = Launch {
        issue: Some(ItemChoice::Pick),
        ci: Some(ItemChoice::Pick),
        ..Launch::default()
    };
    assert_eq!(picked_item(&launch), Some(Picked::Item(ItemKind::Issue)));
    let run = Launch {
        ci: Some(ItemChoice::Pick),
        ..Launch::default()
    };
    assert_eq!(picked_item(&run), Some(Picked::Run));
    assert_eq!(picked_item(&Launch::default()), None);
}

#[test]
fn an_unpicked_item_names_its_flag() {
    let issue = Picked::Item(ItemKind::Issue).unpicked().to_string();
    assert!(issue.contains("--issue"), "{issue}");
    let run = Picked::Run.unpicked().to_string();
    assert!(run.contains("--ci"), "{run}");
}
